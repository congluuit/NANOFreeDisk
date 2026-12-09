// Browser-only stand-in for the Zalo commands (`pnpm dev` without Tauri): Zalo PC
// 26.x with its downloads and chats still on C:, the app already moved to D: by
// hand, and a move that copies, checks and switches on a timer. Nothing touches a
// real folder.

import type { Drive, FolderKind, Issue, MovePlan, MoveProgress, Part, PartId, ZaloFolder, ZaloStatus } from "./types";

const MB = 2 ** 20;
const GB = 2 ** 30;
const LOCAL = "C:\\Users\\nano\\AppData\\Local";
const ROAMING = "C:\\Users\\nano\\AppData\\Roaming";
const NAMES: Record<FolderKind, string> = { data: "ZaloData", downloads: "ZaloPC", app: "Zalo", updater: "zalo-updater" };
const PATHS: Record<FolderKind, string> = {
  data: `${ROAMING}\\ZaloData`,
  downloads: `${LOCAL}\\ZaloPC`,
  app: `${LOCAL}\\Programs\\Zalo`,
  updater: `${LOCAL}\\zalo-updater`,
};

/** Events reach the UI through the main mock (set by it). */
let emit: (event: string, payload: unknown) => void = () => {};
export function setZaloEmit(f: (event: string, payload: unknown) => void): void {
  emit = f;
}

const DRIVES: Drive[] = [
  { root: "C:\\", label: "Windows", fs: "NTFS", kind: "fixed", available: 21 * GB, system: true },
  { root: "D:\\", label: "Data", fs: "NTFS", kind: "fixed", available: 612 * GB, system: false },
  { root: "E:\\", label: "USB", fs: "exFAT", kind: "removable", available: 50 * GB, system: false },
];

const p = (id: PartId, bytes: number, files: number): Part => ({ id, bytes, files });

function folder(kind: FolderKind, parts: Part[], extra: Partial<ZaloFolder> = {}): ZaloFolder {
  const bytes = parts.reduce((s, x) => s + x.bytes, 0);
  return {
    kind,
    path: PATHS[kind],
    placement: "local",
    linkKind: null,
    target: null,
    drive: "C:\\",
    onSystemDrive: true,
    bytes,
    files: parts.reduce((s, x) => s + x.files, 0),
    truncated: false,
    hasLinks: false,
    parts: [...parts].sort((a, b) => b.bytes - a.bytes),
    ...extra,
  };
}

let folders: ZaloFolder[] = [];
export function resetZaloMock(): void {
  folders = [
    folder("downloads", [
      p("video", 10.2 * GB, 1830),
      p("resource", 4.1 * GB, 920),
      p("picture", 1.1 * GB, 15200),
      p("file", 640 * MB, 312),
      p("thumbnails", 236 * MB, 8120),
      p("voice", 88 * MB, 410),
      p("stickers", 61 * MB, 1300),
      p("update", 182 * MB, 1),
    ]),
    folder("data", [p("chats", 610 * MB, 14), p("search-index", 220 * MB, 3), p("cache", 412 * MB, 5210), p("logs", 38 * MB, 64), p("other", 120 * MB, 880)]),
    folder("app", [p("current-version", 640 * MB, 2100), p("old-versions", 1.2 * GB, 4100), p("app-files", 12 * MB, 9)], {
      placement: "linked",
      linkKind: "symlink",
      target: "D:\\ChatSoftware\\Zalo\\Zalo",
      drive: "D:\\",
      onSystemDrive: false,
    }),
    folder("updater", [p("updater", 145 * MB, 1)]),
  ];
  running = [];
}
let running: string[] = [];
resetZaloMock();

function status(): ZaloStatus {
  return {
    found: true,
    folders: folders.map((f) => ({ ...f, parts: f.parts.map((x) => ({ ...x })) })),
    received: { path: "C:\\Users\\nano\\Documents\\Zalo Received Files", bytes: 2.3 * GB, files: 412, onSystemDrive: true },
    running: [...running],
    canMove: true,
    systemDrive: "C:\\",
    recovered: [],
  };
}

const issue = (code: string, extra: Partial<Issue> = {}): Issue => ({ code, folder: null, path: null, need: null, have: null, names: [], ...extra });

function driveOf(path: string): Drive | null {
  const lc = path.toLowerCase();
  return DRIVES.find((d) => lc.startsWith(d.root.toLowerCase())) ?? null;
}

function plan(kinds: FolderKind[], dest: string | null, back: boolean): MovePlan {
  const out: MovePlan = { direction: back ? "back" : "out", items: [], bytes: 0, drive: null, blockers: [], warnings: [] };
  if (!kinds.length) {
    out.blockers.push(issue("nothing-picked"));
    return out;
  }
  if (back) {
    for (const k of kinds) {
      const f = folders.find((x) => x.kind === k);
      if (!f || f.placement !== "linked" || !f.target) {
        out.blockers.push(issue("not-linked", { folder: k }));
        continue;
      }
      out.items.push({ kind: k, path: f.path, target: f.target, bytes: f.bytes });
      out.bytes += f.bytes;
    }
    out.drive = DRIVES[0];
    const need = out.bytes + out.bytes / 20 + 512 * MB;
    if (DRIVES[0].available < need) out.blockers.push(issue("not-enough-space", { need, have: DRIVES[0].available, path: "C:\\" }));
  } else {
    const d = dest ? driveOf(dest) : null;
    if (!dest || !/^[A-Za-z]:\\/.test(dest)) {
      out.blockers.push(issue("dest-not-absolute", { path: dest }));
      return out;
    }
    out.drive = d;
    if (!d) out.blockers.push(issue("dest-unknown-drive", { path: dest }));
    else if (d.kind === "removable") out.warnings.push(issue("dest-removable", { path: d.root }));
    for (const k of kinds) {
      const f = folders.find((x) => x.kind === k);
      if (!f || f.placement !== "local") {
        out.blockers.push(issue("already-linked", { folder: k, path: f?.target ?? null }));
        continue;
      }
      if (d?.system) out.blockers.push(issue("dest-same-drive", { folder: k }));
      const target = `${dest.replace(/\\+$/, "")}\\${NAMES[k]}`;
      out.items.push({ kind: k, path: f.path, target, bytes: f.bytes });
      out.bytes += f.bytes;
    }
    const need = out.bytes + out.bytes / 20 + 512 * MB;
    if (d && d.available < need) out.blockers.push(issue("not-enough-space", { need, have: d.available }));
  }
  if (running.length) out.blockers.push(issue("zalo-running", { names: [...running] }));
  return out;
}

let cancelled = false;

async function move(kinds: FolderKind[], dest: string | null, back: boolean, acceptRemovable: boolean) {
  const checked = plan(kinds, dest, back);
  if (checked.blockers.length || !checked.items.length || (checked.warnings.length && !acceptRemovable)) return { plan: checked, outcomes: [] };
  cancelled = false;
  const outcomes = [];
  const count = checked.items.length;
  for (const [i, item] of checked.items.entries()) {
    const tick = (phase: MoveProgress["phase"], done: number, total: number) =>
      emit("zalo-progress", { folder: item.kind, phase, done, total, index: i + 1, count } satisfies MoveProgress);
    let stopped = false;
    for (const phase of ["copy", "verify"] as const) {
      for (let s = 0; s <= 10; s++) {
        if (cancelled) {
          stopped = true;
          break;
        }
        tick(phase, (item.bytes * s) / 10, item.bytes);
        await new Promise((r) => setTimeout(r, 90));
      }
      if (stopped) break;
    }
    if (stopped) {
      tick("rollback", 0, 0);
      await new Promise((r) => setTimeout(r, 300));
      outcomes.push({ kind: item.kind, ok: false, code: "cancelled", message: "cancelled, nothing changed", bytes: 0, leftover: null });
      break;
    }
    tick("switch", 1, 1);
    tick("cleanup", 1, 1);
    const f = folders.find((x) => x.kind === item.kind);
    if (f) {
      if (back) Object.assign(f, { placement: "local", linkKind: null, target: null, drive: "C:\\", onSystemDrive: true });
      else Object.assign(f, { placement: "linked", linkKind: "junction", target: item.target, drive: checked.drive?.root ?? null, onSystemDrive: false });
    }
    outcomes.push({ kind: item.kind, ok: true, code: null, message: null, bytes: item.bytes, leftover: null });
  }
  return { plan: checked, outcomes };
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const zaloHandlers: Record<string, (a: Record<string, any>) => unknown> = {
  zalo_status: () => status(),
  zalo_drives: () => DRIVES.map((d) => ({ ...d })),
  zalo_plan: ({ kinds, dest, back }) => plan(kinds as FolderKind[], (dest as string | null) ?? null, !!back),
  zalo_move: ({ kinds, dest, back, acceptRemovable }) => move(kinds as FolderKind[], (dest as string | null) ?? null, !!back, !!acceptRemovable),
  zalo_cancel: () => {
    cancelled = true;
  },
  zalo_reveal: () => undefined,
};
