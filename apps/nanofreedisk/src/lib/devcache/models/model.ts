// AI models tab: pure helpers over the scan report (tested in models.test.ts).

import type { SelItem } from "../../selection";
import type { AiModel, ModelSource } from "./types";

export type ModelGroup = "hugging-face" | "ollama" | "lm-studio" | "other";

/** Order of the groups on the page. */
export const GROUP_ORDER: ModelGroup[] = ["hugging-face", "ollama", "lm-studio", "other"];

/** Not used for this many days counts as "not used lately". */
export const UNUSED_DAYS = 90;

const DAY = 86_400;

export function groupOf(source: ModelSource): ModelGroup {
  return source === "hugging-face" || source === "ollama" || source === "lm-studio" ? source : "other";
}

/** `true` when the model's last use is older than {@link UNUSED_DAYS}. */
export function isUnused(m: AiModel, now: number): boolean {
  return m.lastUsed > 0 && now - m.lastUsed > UNUSED_DAYS * DAY;
}

/** A model may be ticked: not blocked and its app not running. */
export function pickable(m: AiModel): boolean {
  return !m.blocked && m.running.length === 0;
}

/** Models shown with the filter, largest first. */
export function visible(models: AiModel[], unusedOnly: boolean, now: number): AiModel[] {
  return models.filter((m) => !unusedOnly || isUnused(m, now)).sort((a, b) => b.bytes - a.bytes || a.name.localeCompare(b.name));
}

export interface Group {
  group: ModelGroup;
  models: AiModel[];
  bytes: number;
  /** Owning apps running now (their models cannot be picked). */
  running: string[];
}

/** `models` grouped by source in {@link GROUP_ORDER}; empty groups left out. */
export function groups(models: AiModel[]): Group[] {
  return GROUP_ORDER.map((group) => {
    const mine = models.filter((m) => groupOf(m.source) === group);
    return {
      group,
      models: mine,
      bytes: mine.reduce((s, m) => s + m.bytes, 0),
      running: [...new Set(mine.flatMap((m) => m.running))].sort(),
    };
  }).filter((g) => g.models.length > 0);
}

/** Rows for the shared selection model: every model is Caution and none is ticked
 *  until the user does it. */
export function selItems(models: AiModel[]): SelItem[] {
  return models.map((m) => ({ id: m.id, bytes: m.bytes, files: m.files, level: "caution", group: groupOf(m.source), locked: !pickable(m) }));
}

export type AgeUnit = "today" | "days" | "months" | "years" | "unknown";

/** How long ago `ts` was, in the largest whole unit. */
export function age(ts: number, now: number): { unit: AgeUnit; n: number } {
  if (!ts) return { unit: "unknown", n: 0 };
  const days = Math.max(0, Math.floor((now - ts) / DAY));
  if (days === 0) return { unit: "today", n: 0 };
  if (days < 60) return { unit: "days", n: days };
  if (days < 730) return { unit: "months", n: Math.floor(days / 30) };
  return { unit: "years", n: Math.floor(days / 365) };
}
