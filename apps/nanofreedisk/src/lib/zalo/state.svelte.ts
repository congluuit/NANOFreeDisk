// Zalo view state (docs/ZALO.md): the status, the destination and its check, the
// running move and its result, and the junk rules picked for cleaning.

import { on } from "../api";
import { formatSize } from "../format";
import { intlLocale, t } from "../i18n.svelte";
import { fail, toast } from "../state.svelte";
import { zaloApi } from "./api";
import { canMoveOut, defaultDest, defaultPicks, destDrives } from "./model";
import type { Drive, FolderKind, MovePlan, MoveProgress, MoveResult, ZaloStatus } from "./types";

export const zl = $state({
  status: null as ZaloStatus | null,
  loading: false,
  /** The status could not be read. */
  error: null as string | null,
  drives: null as Drive[] | null,
  /** Folders ticked for moving out. */
  picked: [] as FolderKind[],
  /** Destination folder (each Zalo folder goes to `<dest>\<its name>`). */
  dest: "",
  /** The check of the current picks and destination. */
  plan: null as MovePlan | null,
  planning: false,
  /** The user said yes to a removable destination. */
  acceptRemovable: false,
  /** Waiting for a yes before moving. */
  confirm: null as null | { back: boolean; kinds: FolderKind[] },
  /** A move is running. */
  moving: null as null | { back: boolean; kinds: FolderKind[] },
  progress: null as MoveProgress | null,
  cancelling: false,
  last: null as (MoveResult & { back: boolean }) | null,
  /** Junk rule ids ticked; `null` until the first Clean scan sets the defaults. */
  junkPicked: null as string[] | null,
  junkConfirm: false,
});

const codeOf = (e: unknown): string => (e && typeof e === "object" && "code" in e ? String((e as { code: unknown }).code) : "");
const messageOf = (e: unknown): string =>
  e && typeof e === "object" && "message" in e ? String((e as { message: unknown }).message) : String(e);

let loading: Promise<void> | null = null;

/** Read the status and the drives (concurrent calls share one load). */
export function loadZalo(): Promise<void> {
  if (loading) return loading;
  zl.loading = true;
  zl.error = null;
  loading = Promise.all([zaloApi.status(), zaloApi.drives().catch(() => [] as Drive[])])
    .then(([status, drives]) => {
      const first = !zl.status;
      zl.status = status;
      zl.drives = drives;
      if (first) zl.picked = defaultPicks(status);
      else zl.picked = zl.picked.filter((k) => status.folders.some((f) => f.kind === k && canMoveOut(f)));
      if (!zl.dest) {
        const d = destDrives(drives)[0];
        if (d) zl.dest = defaultDest(d);
      }
      for (const r of status.recovered) reportRecovery(r.result, r.folder);
      void checkPlan();
    })
    .catch((e) => {
      zl.error = messageOf(e);
    })
    .finally(() => {
      zl.loading = false;
      loading = null;
    });
  return loading;
}

function reportRecovery(result: string, folder: FolderKind): void {
  const name = t(`zl-folder-${folder}`);
  if (result === "finished") toast(t("zl-recovered-finished", { name }), "ok");
  else if (result === "rolledBack") toast(t("zl-recovered-undone", { name }), "info");
  else toast(t("zl-recovered-attention", { name }), "error");
}

let planSeq = 0;

/** Check the picks and the destination (read-only). */
export async function checkPlan(): Promise<void> {
  const seq = ++planSeq;
  if (!zl.status?.canMove || !zl.picked.length || !zl.dest.trim()) {
    zl.plan = null;
    return;
  }
  zl.planning = true;
  try {
    const plan = await zaloApi.plan([...zl.picked], zl.dest.trim(), false);
    if (seq === planSeq) zl.plan = plan;
  } catch (e) {
    if (seq === planSeq) {
      zl.plan = null;
      fail(e);
    }
  } finally {
    if (seq === planSeq) zl.planning = false;
  }
}

let progressOff: (() => void) | null = null;

/** Move `kinds` out to the destination, or `back` home (already confirmed). */
export async function runMove(back: boolean, kinds: FolderKind[]): Promise<void> {
  zl.confirm = null;
  if (zl.moving || !kinds.length) return;
  zl.moving = { back, kinds };
  zl.progress = null;
  zl.cancelling = false;
  zl.last = null;
  try {
    progressOff ??= await on<MoveProgress>("zalo-progress", (p) => {
      if (zl.moving) zl.progress = p;
    });
    const result = await zaloApi.move(kinds, back ? null : zl.dest.trim(), back, zl.acceptRemovable);
    zl.last = { ...result, back };
    if (!result.outcomes.length) {
      // the check failed just before moving: show why
      if (!back) zl.plan = result.plan;
      toast(t("zl-move-blocked"), "error");
    } else {
      const ok = result.outcomes.filter((o) => o.ok);
      const bytes = ok.reduce((s, o) => s + o.bytes, 0);
      if (ok.length === result.outcomes.length && ok.length === kinds.length) {
        toast(t(back ? "zl-back-done" : "zl-move-done", { size: formatSize(bytes, intlLocale()), drive: driveName(result.plan) }), "ok");
      } else {
        toast(t("zl-move-partial"), "error");
      }
    }
  } catch (e) {
    if (codeOf(e) === "busy") toast(t("zl-busy"), "error");
    else fail(e);
  } finally {
    zl.moving = null;
    zl.progress = null;
    zl.cancelling = false;
    zl.acceptRemovable = false;
    await loadZalo();
  }
}

function driveName(plan: MovePlan): string {
  const root = plan.drive?.root ?? "";
  return root.replace(/[\\/]+$/, "");
}

/** Stop the running move: it is undone, nothing is lost. */
export function cancelMove(): void {
  if (!zl.moving) return;
  zl.cancelling = true;
  zaloApi.cancel().catch(fail);
}

export function revealPath(path: string): void {
  zaloApi.reveal(path).catch(fail);
}
