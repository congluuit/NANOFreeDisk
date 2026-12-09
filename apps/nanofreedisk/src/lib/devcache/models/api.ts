// Typed bridge to the AI models commands (src-tauri/src/commands/models.rs).

import { call } from "../../api";
import type { OperationResult } from "../../clean/types";
import type { ModelPlan, ModelsReport } from "./types";

export const modelsApi = {
  scan: () => call<ModelsReport>("models_scan"),
  plan: (ids: string[]) => call<ModelPlan>("models_plan", { ids }),
  clean: (ids: string[]) => call<OperationResult>("models_clean", { ids }),
};
