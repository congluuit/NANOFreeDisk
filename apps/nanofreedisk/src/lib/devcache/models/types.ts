// Shapes of the AI models commands (src-tauri/src/commands/models.rs, crate
// nfd-devtools, module `models`).

export type ModelSource = "hugging-face" | "ollama" | "lm-studio" | "gpt4all" | "whisper" | "torch" | "file";
export type ModelKind = "model" | "dataset" | "space";

export interface AiModel {
  /** Stable key (normalized path of its folder, file or Ollama manifest). */
  id: string;
  name: string;
  source: ModelSource;
  kind: ModelKind;
  path: string;
  store: string;
  /** Bytes freed when it goes (shared Ollama layers not counted). */
  bytes: number;
  /** Ollama: layers other models use too; they stay. */
  sharedBytes: number;
  sharedWith: number;
  files: number;
  modified: number;
  /** Best guess of the last use (Unix seconds). */
  lastUsed: number;
  truncated: boolean;
  /** Programs that must be closed first, and those running at scan time. */
  owners: string[];
  running: string[];
  /** Why it cannot be picked (SafetyGate code, `contains-history`, `too-large`). */
  blocked: string | null;
}

export interface ModelStore {
  source: ModelSource;
  path: string;
}

export interface ModelsReport {
  models: AiModel[];
  stores: ModelStore[];
  totalBytes: number;
  cancelled: boolean;
}

export interface ModelPlan {
  models: number;
  items: number;
  bytes: number;
  keptShared: number;
  refused: string[];
  /** Owning programs running now: the removal is refused until they are closed. */
  running: string[];
}
