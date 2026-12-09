// The Zalo view's pure helpers: totals by drive, what each folder allows, the
// destination, the breakdown bar, the junk rules and the move's progress.
import { test } from "node:test";
import assert from "node:assert/strict";

import {
  barParts,
  canMoveBack,
  canMoveOut,
  defaultDest,
  defaultJunkPicks,
  defaultPicks,
  destDrives,
  driveLetter,
  driveOfPath,
  orderedFolders,
  overallProgress,
  pickedBytes,
  targetOf,
  totals,
  zaloRules,
} from "./zalo/model.ts";
import type { RuleSummary } from "./clean/types";
import type { Drive, ZaloFolder, ZaloStatus } from "./zalo/types";

const GB = 2 ** 30;

function folder(kind: ZaloFolder["kind"], bytes: number, extra: Partial<ZaloFolder> = {}): ZaloFolder {
  return {
    kind,
    path: `C:\\Users\\a\\AppData\\${kind}`,
    placement: "local",
    linkKind: null,
    target: null,
    drive: "C:\\",
    onSystemDrive: true,
    bytes,
    files: 1,
    truncated: false,
    hasLinks: false,
    parts: [],
    ...extra,
  };
}

function status(folders: ZaloFolder[]): ZaloStatus {
  return { found: true, folders, received: null, running: [], canMove: true, systemDrive: "C:\\", recovered: [] };
}

const linked = (kind: ZaloFolder["kind"], bytes: number): ZaloFolder =>
  folder(kind, bytes, { placement: "linked", linkKind: "symlink", target: `E:\\Chat\\${kind}`, drive: "E:\\", onSystemDrive: false });

const drive = (root: string, kind: Drive["kind"], available: number, system = false): Drive => ({ root, label: "", fs: "NTFS", kind, available, system });

test("totals split the Windows drive from other drives, broken links count nowhere", () => {
  const s = status([folder("data", 2 * GB), linked("app", 3 * GB), folder("updater", 1 * GB, { placement: "broken", onSystemDrive: true }), folder("downloads", 5 * GB)]);
  assert.deepEqual(totals(s), { all: 10 * GB, system: 7 * GB, elsewhere: 3 * GB });
});

test("folders are shown downloads first and missing ones are left out", () => {
  const s = status([folder("updater", 1), folder("data", 1), folder("app", 1, { placement: "missing" }), folder("downloads", 1)]);
  assert.deepEqual(
    orderedFolders(s).map((f) => f.kind),
    ["downloads", "data", "updater"],
  );
});

test("only real folders without links inside can move out; only links can come back", () => {
  assert.ok(canMoveOut(folder("data", 1)));
  assert.ok(!canMoveOut(folder("data", 1, { hasLinks: true })));
  assert.ok(!canMoveOut(linked("data", 1)));
  assert.ok(!canMoveOut(folder("data", 1, { placement: "broken" })));
  assert.ok(canMoveBack(linked("data", 1)));
  assert.ok(!canMoveBack(folder("data", 1)));
  assert.ok(!canMoveBack(folder("data", 1, { placement: "broken" })));
});

test("folders moved by hand are not picked; the rest on C: are", () => {
  // the user's own setup: every folder already a symbolic link to E:
  const all = status([linked("data", 1), linked("downloads", 1), linked("app", 1), linked("updater", 1)]);
  assert.deepEqual(defaultPicks(all), []);
  const mixed = status([folder("data", 1), linked("app", 1), folder("downloads", 1), folder("updater", 1, { onSystemDrive: false, drive: "D:\\" })]);
  assert.deepEqual(defaultPicks(mixed), ["downloads", "data"]);
  assert.equal(pickedBytes(status([folder("data", 2), folder("app", 3), folder("updater", 4)]), ["data", "updater"]), 6);
});

test("destination drives: not the Windows drive, not network, fixed first then most free", () => {
  const list = destDrives([
    drive("C:\\", "fixed", 900, true),
    drive("U:\\", "removable", 2000),
    drive("D:\\", "fixed", 100),
    drive("N:\\", "network", 5000),
    drive("E:\\", "fixed", 500),
  ]);
  assert.deepEqual(
    list.map((d) => d.root),
    ["E:\\", "D:\\", "U:\\"],
  );
  assert.equal(defaultDest(drive("E:\\", "fixed", 1)), "E:\\NANOFreeDisk\\Zalo");
  assert.equal(defaultDest(drive("E:", "fixed", 1)), "E:\\NANOFreeDisk\\Zalo");
});

test("a destination keeps each folder's own name", () => {
  assert.equal(targetOf("E:\\Apps\\Zalo\\", "data"), "E:\\Apps\\Zalo\\ZaloData");
  assert.equal(targetOf("E:\\Apps", "downloads"), "E:\\Apps\\ZaloPC");
  assert.equal(targetOf("E:\\Apps", "app"), "E:\\Apps\\Zalo");
  assert.equal(targetOf("E:\\Apps", "updater"), "E:\\Apps\\zalo-updater");
});

test("drive letters and the drive of a typed path", () => {
  assert.equal(driveLetter("e:\\"), "E:");
  assert.equal(driveLetter(null), "");
  const drives = [drive("C:\\", "fixed", 1, true), drive("E:\\", "fixed", 1)];
  assert.equal(driveOfPath(drives, "e:/Zalo")?.root, "E:\\");
  assert.equal(driveOfPath(drives, "E:"), drives[1]);
  assert.equal(driveOfPath(drives, "F:\\x"), null);
});

test("the breakdown bar keeps the biggest parts and sums the rest as Other", () => {
  const parts = [
    { id: "video", bytes: 50, files: 1 },
    { id: "picture", bytes: 30, files: 1 },
    { id: "file", bytes: 10, files: 1 },
    { id: "voice", bytes: 5, files: 1 },
    { id: "stickers", bytes: 3, files: 1 },
    { id: "update", bytes: 2, files: 1 },
    { id: "thumbnails", bytes: 0, files: 0 },
  ] as const;
  const bar = barParts([...parts], 4);
  assert.deepEqual(
    bar.map((p) => [p.id, p.bytes]),
    [
      ["video", 50],
      ["picture", 30],
      ["file", 10],
      ["voice", 5],
      ["other", 5],
    ],
  );
  // an existing Other part absorbs the rest
  const withOther = barParts(
    [
      { id: "chats", bytes: 9, files: 1 },
      { id: "other", bytes: 8, files: 1 },
      { id: "cache", bytes: 1, files: 1 },
    ],
    2,
  );
  assert.deepEqual(
    withOther.map((p) => [p.id, p.bytes]),
    [
      ["chats", 9],
      ["other", 9],
    ],
  );
});

function rule(ruleId: string, level: RuleSummary["level"], bytes: number, candidates = 1): RuleSummary {
  return {
    ruleId,
    packId: "chat-apps",
    app: "Zalo",
    vendor: "VNG",
    category: "chat",
    level,
    impact: "",
    impactVi: "",
    requiresClosed: [],
    running: [],
    bytes,
    files: 1,
    candidates,
    skipped: 0,
    refused: 0,
    truncated: false,
  } as RuleSummary;
}

test("junk: Zalo's rules only, protected and empty ones out, Safe first, only Safe ticked", () => {
  const rules = zaloRules([
    rule("browser.chrome.cache", "safe", 900),
    rule("zalo.chats", "protected", 0, 0),
    rule("zalo.viewed-media", "caution", 5000),
    rule("zalo.logs", "safe", 10),
    rule("zalo.cache", "safe", 400),
    rule("zalo.thumbnails", "safe", 0, 0),
  ]);
  assert.deepEqual(
    rules.map((r) => r.ruleId),
    ["zalo.cache", "zalo.logs", "zalo.viewed-media"],
  );
  assert.deepEqual(defaultJunkPicks(rules), ["zalo.cache", "zalo.logs"]);
  assert.deepEqual(zaloRules(undefined), []);
});

test("move progress runs 0 to 1 across folders and phases", () => {
  assert.equal(overallProgress(null), 0);
  const p = (index: number, phase: "copy" | "verify" | "cleanup", done: number) => overallProgress({ folder: "data", phase, done, total: 100, index, count: 2 });
  assert.equal(p(1, "copy", 0), 0);
  assert.ok(Math.abs(p(1, "copy", 100) - 0.275) < 1e-9);
  assert.ok(p(1, "verify", 50) > p(1, "copy", 100));
  assert.equal(p(2, "cleanup", 100), 1);
  // a zero-byte folder does not divide by zero
  assert.equal(overallProgress({ folder: "data", phase: "copy", done: 0, total: 0, index: 1, count: 1 }), 0);
});
