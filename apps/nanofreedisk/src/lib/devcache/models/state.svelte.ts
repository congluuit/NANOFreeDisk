// AI models tab state: the last scan, the ticked models and the confirmation. The
// removal shows its progress and result in the DevCache view like every other tab.

import { errorText, on } from "../../api";
import type { CleanProgress } from "../../clean/types";
import { formatSize } from "../../format";
import { intlLocale, t } from "../../i18n.svelte";
import { app, fail, toast } from "../../state.svelte";
import { dev } from "../state.svelte";
import { modelsApi } from "./api";
import type { ModelPlan, ModelsReport } from "./types";

export const models = $state({
  report: null as ModelsReport | null,
  loading: false,
  /** Why the last scan failed (shown with a retry). */
  error: null as string | null,
  /** Ticked model ids (nothing is ticked by the app). */
  picked: [] as string[],
  unusedOnly: false,
  /** Confirmation dialog: what removing the ticked models does. */
  confirm: null as ModelPlan | null,
});

let scanning: Promise<void> | null = null;

/** Find the installed models (read-only). Concurrent calls share one scan. */
export function loadModels(): Promise<void> {
  if (scanning) return scanning;
  models.loading = true;
  models.error = null;
  scanning = modelsApi
    .scan()
    .then((r) => {
      models.report = r;
      const ids = new Set(r.models.map((m) => m.id));
      models.picked = models.picked.filter((id) => ids.has(id));
    })
    .catch((e) => {
      models.error = errorText(e);
    })
    .finally(() => {
      models.loading = false;
      scanning = null;
    });
  return scanning;
}

/** Open the confirmation for `ids`. */
export async function confirmModels(ids: string[]): Promise<void> {
  if (!ids.length) return;
  try {
    models.confirm = await modelsApi.plan(ids);
  } catch (e) {
    fail(e);
  }
}

let progressOff: (() => void) | null = null;

/** Move the ticked models to the quarantine (already confirmed). */
export async function removeModels(ids: string[]): Promise<void> {
  if (dev.running || !ids.length) return;
  models.confirm = null;
  dev.running = { done: 0, total: 0, freed: 0, path: "" };
  dev.last = null;
  try {
    progressOff ??= await on<CleanProgress>("clean-progress", (p) => {
      if (dev.running) dev.running = p;
    });
    const result = await modelsApi.clean(ids);
    dev.last = result;
    toast(
      t("clean-result", { size: formatSize(result.freed, intlLocale()), done: result.done + result.partial, skipped: result.skipped + result.failed }),
      result.failed ? "error" : "ok",
    );
    if (result.journalError) toast(t("clean-journal-failed", { error: result.journalError }), "error");
    models.picked = [];
  } catch (e) {
    const err = e as { code?: string; message?: string } | null;
    if (err?.code === "app-running") toast(t("mdl-close-first", { apps: err.message ?? "" }), "error");
    else fail(e);
  } finally {
    dev.running = null;
    models.report = null;
    app.version++;
    void loadModels();
  }
}
