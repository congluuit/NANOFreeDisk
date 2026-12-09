// Browser-only stand-in for the AI models commands (`pnpm dev` without Tauri): a PC
// with a Hugging Face cache, Ollama models sharing a base layer, LM Studio, Whisper
// and two loose GGUF files. Removing "frees" the bytes; nothing touches a real disk.

import type { OperationResult } from "../../clean/types";
import type { AiModel, ModelPlan, ModelsReport } from "./types";

const MB = 2 ** 20;
const GB = 2 ** 30;
const DAY = 86_400;
const now = () => Math.floor(Date.now() / 1000);
const HOME = "C:\\Users\\nano";
const HUB = `${HOME}\\.cache\\huggingface\\hub`;
const OLLAMA = `${HOME}\\.ollama\\models`;

function m(name: string, source: AiModel["source"], path: string, store: string, bytes: number, daysAgo: number, extra: Partial<AiModel> = {}): AiModel {
  const owners = source === "ollama" ? ["ollama.exe", "ollama app.exe"] : source === "lm-studio" ? ["LM Studio.exe"] : [];
  return {
    id: path.replace(/\\/g, "/").toLowerCase(),
    name,
    source,
    kind: "model",
    path,
    store,
    bytes,
    sharedBytes: 0,
    sharedWith: 0,
    files: Math.max(1, Math.round(bytes / (900 * MB))),
    modified: now() - daysAgo * DAY,
    lastUsed: now() - daysAgo * DAY,
    truncated: false,
    owners,
    running: [],
    blocked: null,
    ...extra,
  };
}

function hf(repo: string, bytes: number, daysAgo: number, extra: Partial<AiModel> = {}): AiModel {
  const kind = extra.kind ?? "model";
  const prefix = kind === "dataset" ? "datasets" : kind === "space" ? "spaces" : "models";
  return m(repo, "hugging-face", `${HUB}\\${prefix}--${repo.replace("/", "--")}`, HUB, bytes, daysAgo, extra);
}

function ollama(name: string, bytes: number, daysAgo: number, extra: Partial<AiModel> = {}): AiModel {
  const [model, tag] = name.split(":");
  return m(name, "ollama", `${OLLAMA}\\manifests\\registry.ollama.ai\\library\\${model}\\${tag}`, OLLAMA, bytes, daysAgo, { files: 4, ...extra });
}

let report: ModelsReport | null = null;

function build(): ModelsReport {
  const models: AiModel[] = [
    hf("meta-llama/Llama-3.1-8B-Instruct", 15.0 * GB, 140),
    hf("black-forest-labs/FLUX.1-schnell", 23.8 * GB, 21),
    hf("openai/whisper-large-v3", 2.9 * GB, 210),
    hf("sentence-transformers/all-MiniLM-L6-v2", 87 * MB, 3),
    hf("HuggingFaceFW/fineweb-edu", 4.1 * GB, 320, { kind: "dataset" }),
    ollama("llama3.1:8b", 4.7 * GB, 6),
    ollama("qwen2.5-coder:14b", 9.0 * GB, 95),
    ollama("qwen2.5-coder:7b", 4.4 * GB, 96, { sharedWith: 1, sharedBytes: 1.2 * MB }),
    ollama("nomic-embed-text:latest", 274 * MB, 40),
    m("lmstudio-community/gemma-2-9b-it-GGUF", "lm-studio", `${HOME}\\.lmstudio\\models\\lmstudio-community\\gemma-2-9b-it-GGUF`, `${HOME}\\.lmstudio\\models`, 5.8 * GB, 180),
    m("large-v3", "whisper", `${HOME}\\.cache\\whisper\\large-v3.pt`, `${HOME}\\.cache\\whisper`, 2.9 * GB, 400, { files: 1 }),
    m("mistral-7b-instruct-v0.2.Q4_K_M.gguf", "file", `${HOME}\\Downloads\\mistral-7b-instruct-v0.2.Q4_K_M.gguf`, `${HOME}\\Downloads`, 4.1 * GB, 260, { files: 1 }),
    m("sd_xl_base_1.0.safetensors", "file", `${HOME}\\Documents\\ComfyUI\\models\\checkpoints\\sd_xl_base_1.0.safetensors`, `${HOME}\\Documents`, 6.5 * GB, 75, { files: 1 }),
  ];
  // the 7b and 14b coder tags share a template layer
  const q14 = models.find((x) => x.name === "qwen2.5-coder:14b")!;
  q14.sharedWith = 1;
  q14.sharedBytes = 1.2 * MB;
  models.sort((a, b) => b.bytes - a.bytes);
  return { models, stores: [], totalBytes: models.reduce((s, x) => s + x.bytes, 0), cancelled: false };
}

const get = (): ModelsReport => (report ??= build());

function plan(ids: string[]): ModelPlan {
  const picked = get().models.filter((x) => ids.includes(x.id));
  const ollamaPicked = picked.filter((x) => x.source === "ollama");
  // shared layers go too when every model that uses them is picked
  const bothCoders = ["qwen2.5-coder:14b", "qwen2.5-coder:7b"].every((n) => ollamaPicked.some((x) => x.name === n));
  const shared = ollamaPicked.some((x) => x.sharedWith > 0) && !bothCoders ? 1.2 * MB : 0;
  return {
    models: picked.length,
    items: picked.reduce((s, x) => s + x.files, 0),
    bytes: picked.reduce((s, x) => s + x.bytes, 0) + (bothCoders ? 1.2 * MB : 0),
    keptShared: shared,
    refused: [],
    running: [],
  };
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const modelsHandlers: Record<string, (a: Record<string, any>) => unknown> = {
  models_scan: () => structuredClone(get()),
  models_plan: ({ ids }) => plan(ids),
  models_clean: ({ ids }): OperationResult => {
    const r = get();
    const p = plan(ids);
    r.models = r.models.filter((x) => !ids.includes(x.id));
    // a layer shared by the two coder tags is no longer shared once one of them is gone
    const coders = r.models.filter((x) => x.name.startsWith("qwen2.5-coder:"));
    if (coders.length < 2) for (const c of coders) Object.assign(c, { sharedWith: 0, sharedBytes: 0 });
    r.totalBytes = r.models.reduce((s, x) => s + x.bytes, 0);
    return { id: `mock-models-${now()}`, freed: p.bytes, done: p.items, partial: 0, skipped: 0, failed: 0, cancelled: false, problems: [], journalError: null };
  },
};
