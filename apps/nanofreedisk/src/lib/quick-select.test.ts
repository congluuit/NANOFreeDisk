// Quick clean selection: pieces of a row ticked on their own, the totals and the run
// plan without the pieces left out, the tri-state boxes, "Select all", "Back to
// recommended", the category bar and the hero figure.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { buildRows, narrow, pieceId, runPlan, totals, type Inputs, type Row } from "./quick/model.ts";
import {
  allState,
  found,
  fromUnits,
  isRecommended,
  pickedUnits,
  pieceOn,
  recommended,
  rowPick,
  segments,
  selectEverything,
  splitSize,
  toggleRow,
  togglePiece,
  units,
  type Selection,
} from "./quick/select.ts";
import { summarize } from "./selection.ts";
import type { CleanScan, RuleSummary } from "./clean/types.ts";

const GB = 2 ** 30;

function rule(ruleId: string, level: RuleSummary["level"], bytes: number, extra: Partial<RuleSummary> = {}): RuleSummary {
  return {
    ruleId,
    packId: "p",
    app: ruleId,
    vendor: "v",
    category: "cache",
    level,
    impact: "",
    impactVi: null,
    requiresClosed: [],
    running: [],
    bytes,
    files: 10,
    candidates: bytes > 0 ? 1 : 0,
    skipped: 0,
    refused: 0,
    truncated: false,
    ...extra,
  };
}

const junk = (rules: RuleSummary[]): CleanScan => ({ at: 1, rules, packs: [], safe: 0, caution: 0, advanced: 0 });
const base: Inputs = { junk: null, dev: null, bin: null, root: "C:\\", empty: null, links: null, advice: null, large: null, dupes: null };

/** Safe junk a (1 GB) and b (2 GB, chrome.exe running), caution junk c (4 GB). */
function rows(): Row[] {
  return buildRows({ ...base, junk: junk([rule("a", "safe", GB), rule("b", "safe", 2 * GB, { running: ["chrome.exe"] }), rule("c", "caution", 4 * GB)]) });
}
const row = (rs: Row[], id: string) => rs.find((r) => r.id === id) as Row;

test("a rule row is made of pieces, one per rule", () => {
  const r = row(rows(), "junk");
  assert.deepEqual(
    r.pieces.map((p) => p.key),
    ["b", "a"],
  );
  assert.equal(r.pieces[0].skipBytes, 2 * GB, "what an open app holds is marked on its own piece");
  assert.ok(r.details.every((d) => d.pick != null));
});

test("leaving a piece out narrows the row, the totals and the run plan", () => {
  const rs = rows();
  const off = [pieceId("junk", "b")];
  const n = narrow(row(rs, "junk"), off);
  assert.equal(n.bytes, GB);
  assert.deepEqual(n.ruleIds, ["a"]);
  assert.deepEqual(n.running, [], "the app of the piece left out no longer has to be closed");
  const t = totals(rs, ["junk"], off);
  assert.equal(t.bytes, GB);
  assert.equal(t.skipBytes, 0);
  assert.ok(!t.upTo);
  assert.deepEqual(runPlan(rs, ["junk"], off)[0].ruleIds, ["a"]);
  // every piece left out: the row is not ticked at all
  const none = [pieceId("junk", "a"), pieceId("junk", "b")];
  assert.equal(totals(rs, ["junk"], none).rows, 0);
  assert.deepEqual(runPlan(rs, ["junk"], none), []);
});

test("the row box is tri-state and shows ticked of total", () => {
  const rs = rows();
  const r = row(rs, "junk");
  let sel: Selection = recommended(rs);
  assert.deepEqual(rowPick(r, sel), { state: "all", bytes: 3 * GB, total: 3 * GB });
  sel = togglePiece(rs, sel, "junk", "b");
  assert.deepEqual(rowPick(r, sel), { state: "some", bytes: GB, total: 3 * GB });
  assert.ok(!pieceOn(r, "b", sel));
  assert.ok(pieceOn(r, "a", sel));
  // a partly ticked row's box ticks everything, a fully ticked one unticks it
  sel = toggleRow(rs, sel, "junk");
  assert.equal(rowPick(r, sel).state, "all");
  assert.deepEqual(sel.off, []);
  sel = toggleRow(rs, sel, "junk");
  assert.equal(rowPick(r, sel).state, "none");
});

test("ticking one piece of an unticked row ticks only that piece", () => {
  const rs = rows();
  const sel = togglePiece(rs, { ticks: [], off: [] }, "junk-caution", "c");
  assert.equal(rowPick(row(rs, "junk-caution"), sel).state, "all", "a one-piece row is whole");
  const two = togglePiece(rs, { ticks: [], off: [] }, "junk", "a");
  assert.deepEqual(rowPick(row(rs, "junk"), two), { state: "some", bytes: GB, total: 3 * GB });
  // unticking the last ticked piece unticks the row and forgets its pieces
  const back = togglePiece(rs, two, "junk", "a");
  assert.deepEqual(back, { ticks: [], off: [] });
});

test("rows that are not tickable never change", () => {
  const rs = buildRows({ ...base, bin: { bytes: GB, items: 1, drives: [], settled: 0 } });
  const sel = { ticks: [], off: [] };
  assert.equal(toggleRow(rs, sel, "bin"), sel);
  assert.equal(rowPick(row(rs, "bin"), sel).state, "none");
});

test("select all, back to recommended and the Select all box", () => {
  const rs = rows();
  const rec = recommended(rs);
  assert.deepEqual(rec.ticks, ["junk"], "Caution junk is never suggested");
  assert.ok(isRecommended(rs, rec));
  assert.equal(allState(rs, rec), "some");
  const all = selectEverything(rs);
  assert.deepEqual(all.ticks.sort(), ["junk", "junk-caution"]);
  assert.equal(allState(rs, all), "all");
  assert.ok(totals(rs, all.ticks, all.off).caution, "the confirmation still asks for Caution");
  assert.ok(!isRecommended(rs, all));
  assert.equal(allState(rs, { ticks: [], off: [] }), "none");
  // the same pieces, reached another way, are still the recommended set
  const again = togglePiece(rs, togglePiece(rs, rec, "junk", "a"), "junk", "a");
  assert.ok(isRecommended(rs, again));
});

test("the selection round-trips through the shared selection bar's items", () => {
  const rs = rows();
  const sel = togglePiece(rs, recommended(rs), "junk", "b");
  const ids = pickedUnits(rs, sel);
  assert.deepEqual(ids, [pieceId("junk", "a")]);
  assert.deepEqual(fromUnits(rs, ids), sel);
  assert.deepEqual(fromUnits(rs, []), { ticks: [], off: [] });
  // the bar counts what an open app holds apart, like the totals
  const s = summarize(units(rs), pickedUnits(rs, recommended(rs)), false);
  const t = totals(rs, ["junk"]);
  assert.equal(s.bytes, t.bytes);
  assert.equal(s.skipBytes, t.skipBytes);
  assert.deepEqual(s.skipReasons, ["chrome.exe"]);
});

test("rows without pieces are one item", () => {
  const rs = buildRows({
    ...base,
    empty: { rows: [{ id: 9, name: "e", kind: "dir", logical: 0, onDisk: 0, files: 0, mtime: 0, attrs: [], hasChildren: false, hardlinkDup: false, path: "C:\\e", nested: 0, clutter: 0 }], matched: 1, totalDirs: 1 },
  });
  assert.deepEqual(
    units(rs).map((u) => u.id),
    ["empty"],
  );
  assert.deepEqual(fromUnits(rs, ["empty"]), { ticks: ["empty"], off: [] });
});

test("the category bar: one segment per tickable row, sized by share", () => {
  const rs = rows();
  const sel = togglePiece(rs, recommended(rs), "junk", "b");
  const segs = segments(rs, sel);
  assert.deepEqual(
    segs.map((s) => s.id),
    ["junk", "junk-caution"],
  );
  assert.equal(segs[0].share, 3 / 7);
  assert.equal(segs[0].state, "some");
  assert.equal(segs[0].picked, GB);
  assert.equal(segs[1].state, "none");
  assert.ok(Math.abs(segs.reduce((s, x) => s + x.share, 0) - 1) < 1e-9);
  assert.deepEqual(segments([], sel), []);
});

test("the hero counts what can be cleaned here, before any tick", () => {
  const rs = rows();
  const f = found(rs);
  assert.equal(f.bytes, 7 * GB, "what an open app holds is part of what was found");
  assert.equal(f.count, 30);
  assert.ok(f.upTo, "two rule walks may overlap");
  const one = found(buildRows({ ...base, junk: junk([rule("a", "safe", GB), rule("b", "safe", GB, { running: ["x.exe"] })]) }));
  assert.equal(one.bytes, 2 * GB);
  assert.ok(!one.upTo, "an open app alone does not make what was found an estimate");
  const withLook = buildRows({ ...base, junk: junk([rule("a", "safe", GB)]), large: { large: { rows: [], matched: 0, matchedOnDisk: 0 }, stale: { rows: [], matched: 0, matchedOnDisk: 0 }, installers: { rows: [], matched: 0, matchedOnDisk: 0 }, distinctFiles: 3, distinctOnDisk: 20 * GB } });
  assert.equal(found(withLook).bytes, GB, "worth a look is not counted");
});

test("a formatted size splits into the figure and the unit", () => {
  assert.deepEqual(splitSize("21.9 GB"), { value: "21.9", unit: "GB" });
  assert.deepEqual(splitSize("1.234,5 MB"), { value: "1.234,5", unit: "MB" });
  assert.deepEqual(splitSize("0 B"), { value: "0", unit: "B" });
  assert.deepEqual(splitSize("12"), { value: "12", unit: "" });
});

test("the hero, bar and toolbar texts exist in both languages", () => {
  const needed = [
    "quick-hero-label",
    "quick-hero-label-upto",
    "quick-hero-found",
    "quick-hero-found-upto",
    "quick-hero-bar",
    "quick-seg-all",
    "quick-seg-some",
    "quick-seg-none",
    "quick-select-all",
    "quick-reset",
    "quick-reset-hint",
    "quick-of-total",
  ];
  for (const lang of ["en", "vi"]) {
    const text = readFileSync(new URL(`../../../../locales/${lang}/quick.ftl`, import.meta.url), "utf8");
    const have = new Set(text.split(/\r?\n/).map((l) => /^([a-z][\w-]*)\s*=/.exec(l)?.[1]));
    const missing = needed.filter((k) => !have.has(k));
    assert.deepEqual(missing, [], `${lang}: ${missing.join(", ")}`);
    const app = readFileSync(new URL(`../../../../locales/${lang}/app.ftl`, import.meta.url), "utf8");
    assert.ok(/^drive-free-left =/m.test(app) && /^drive-low =/m.test(app), lang);
  }
});
