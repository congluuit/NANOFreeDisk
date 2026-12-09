// Quick clean selection: what is ticked, as row ticks plus the pieces left out of a
// ticked row (`off`). Pure functions (tested in quick-select.test.ts) for the hero
// figure, the category bar, the tri-state row boxes, "Select all", "Back to
// recommended" and the shared selection bar. Ticking never runs anything: the
// confirmation and each tool's own Planner, SafetyGate and Executor still decide.

import { QUICK_ROW, toneVar } from "../category.ts";
import type { SelItem } from "../selection.ts";
import { PATH_SOURCES, chosen, defaultTicks, pieceId, totals, type Row, type RowId } from "./model.ts";

export interface Selection {
  ticks: RowId[];
  /** Pieces of ticked rows left out (`pieceId(row, key)`). */
  off: string[];
}

export type PickState = "all" | "some" | "none";

const tickable = (rows: Row[]) => rows.filter((r) => r.tickable);
const sum = <T>(xs: T[], f: (x: T) => number): number => xs.reduce((s, x) => s + f(x), 0);

/** How much of `row` is ticked: the state of its box, the ticked bytes and its total. */
export function rowPick(row: Row, sel: Selection): { state: PickState; bytes: number; total: number } {
  const n = row.tickable ? chosen([row], sel.ticks, sel.off)[0] : undefined;
  if (!n) return { state: "none", bytes: 0, total: row.bytes };
  return { state: n.pieces.length < row.pieces.length ? "some" : "all", bytes: n.bytes, total: row.bytes };
}

/** `true` when piece `key` of `row` is ticked. */
export function pieceOn(row: Row, key: string, sel: Selection): boolean {
  return sel.ticks.includes(row.id) && !sel.off.includes(pieceId(row.id, key));
}

const withoutRow = (sel: Selection, id: RowId): Selection => ({
  ticks: sel.ticks.filter((x) => x !== id),
  off: sel.off.filter((x) => !x.startsWith(`${id}/`)),
});

/** The row's box: all ticked goes to none, none or some goes to all. */
export function toggleRow(rows: Row[], sel: Selection, id: RowId): Selection {
  const row = rows.find((r) => r.id === id);
  if (!row?.tickable) return sel;
  const rest = withoutRow(sel, id);
  return rowPick(row, sel).state === "all" ? rest : { ticks: [...rest.ticks, id], off: rest.off };
}

/** One piece's box. Ticking a piece of an unticked row ticks only that piece;
 * unticking the last ticked piece unticks the row. */
export function togglePiece(rows: Row[], sel: Selection, id: RowId, key: string): Selection {
  const row = rows.find((r) => r.id === id);
  if (!row?.tickable || !row.pieces.some((p) => p.key === key)) return sel;
  const pid = pieceId(id, key);
  if (!sel.ticks.includes(id)) {
    const others = row.pieces.filter((p) => p.key !== key).map((p) => pieceId(id, p.key));
    return { ticks: [...sel.ticks, id], off: [...withoutRow(sel, id).off, ...others] };
  }
  if (sel.off.includes(pid)) return { ticks: sel.ticks, off: sel.off.filter((x) => x !== pid) };
  const next: Selection = { ticks: sel.ticks, off: [...sel.off, pid] };
  return rowPick(row, next).state === "none" ? withoutRow(sel, id) : next;
}

/** Everything Quick clean can run (Caution junk included: the confirmation asks). */
export const selectEverything = (rows: Row[]): Selection => ({ ticks: tickable(rows).map((r) => r.id), off: [] });

/** What Quick clean suggests when the result opens. */
export const recommended = (rows: Row[]): Selection => ({ ticks: defaultTicks(rows), off: [] });

// ── The selection as flat items (the shared selection bar, "Select all") ──

/** Every piece (or whole row) that can be ticked, as items of the shared selection
 * model. What an open app holds is marked as likely skipped, like the totals do. */
export function units(rows: Row[]): SelItem[] {
  return tickable(rows).flatMap((r): SelItem[] =>
    r.pieces.length
      ? r.pieces.map((p) => ({ id: pieceId(r.id, p.key), bytes: p.bytes, files: p.count, level: null, skip: p.skipBytes > 0 ? p.running.join(", ") : null }))
      : [{ id: r.id, bytes: r.bytes, files: r.count, level: null, skip: r.skipBytes > 0 ? r.running.join(", ") : null }],
  );
}

/** Ids of the ticked items of `units`. */
export function pickedUnits(rows: Row[], sel: Selection): string[] {
  return chosen(rows, sel.ticks, sel.off).flatMap((n) => (n.pieces.length ? n.pieces.map((p) => pieceId(n.id, p.key)) : [n.id]));
}

/** The selection back from item ids (unknown ids ignored). */
export function fromUnits(rows: Row[], ids: Iterable<string>): Selection {
  const set = new Set(ids);
  const sel: Selection = { ticks: [], off: [] };
  for (const r of tickable(rows)) {
    if (!r.pieces.length) {
      if (set.has(r.id)) sel.ticks.push(r.id);
      continue;
    }
    const off = r.pieces.map((p) => pieceId(r.id, p.key)).filter((id) => !set.has(id));
    if (off.length === r.pieces.length) continue;
    sel.ticks.push(r.id);
    sel.off.push(...off);
  }
  return sel;
}

/** State of the "Select all" box. */
export function allState(rows: Row[], sel: Selection): PickState {
  const n = pickedUnits(rows, sel).length;
  return n === 0 ? "none" : n === units(rows).length ? "all" : "some";
}

/** `true` when the selection is exactly what Quick clean suggests. */
export function isRecommended(rows: Row[], sel: Selection): boolean {
  const a = pickedUnits(rows, sel).sort();
  const b = pickedUnits(rows, recommended(rows)).sort();
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

// ── The hero ──

/** What the scan found that Quick clean can run, before any tick: total bytes (what
 * an open app holds included), items, and whether several sources may overlap. */
export function found(rows: Row[]): { bytes: number; count: number; upTo: boolean } {
  const all = selectEverything(rows);
  const t = totals(rows, all.ticks);
  const sources = chosen(rows, all.ticks).filter((r) => PATH_SOURCES.includes(r.id)).length;
  return { bytes: t.bytes + t.skipBytes, count: t.count, upTo: sources > 1 };
}

export interface Segment {
  id: RowId;
  /** The row's whole size and the ticked part of it. */
  bytes: number;
  picked: number;
  /** Share of the bar (0..1). */
  share: number;
  state: PickState;
}

/** One segment per tickable row with a size, in list order, as wide as its share. */
export function segments(rows: Row[], sel: Selection): Segment[] {
  const withSize = tickable(rows).filter((r) => r.bytes > 0);
  const total = sum(withSize, (r) => r.bytes);
  if (total <= 0) return [];
  return withSize.map((r) => {
    const p = rowPick(r, sel);
    return { id: r.id, bytes: r.bytes, picked: p.bytes, share: r.bytes / total, state: p.state };
  });
}

/** Theme token of each row's color: its category (category.ts), so the bar segment,
 * the row's swatch and the row's icon share one color. Rows without a category have
 * none. */
export const ROW_COLOR: Partial<Record<RowId, string>> = Object.fromEntries(
  Object.entries(QUICK_ROW).flatMap(([id, r]) => (r.tone ? [[id, toneVar(r.tone)]] : [])),
);

/** A formatted size split into the figure and the unit ("21.9 GB" to "21.9", "GB"). */
export function splitSize(text: string): { value: string; unit: string } {
  const m = /^(.*\S)\s+(\S+)$/u.exec(text.trim());
  return m ? { value: m[1], unit: m[2] } : { value: text.trim(), unit: "" };
}
