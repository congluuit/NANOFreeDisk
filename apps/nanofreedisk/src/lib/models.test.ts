// DevCache → AI models: grouping, the "not used for 3 months" filter, what may be
// ticked and the "last used" wording.
import { test } from "node:test";
import assert from "node:assert/strict";

import { age, groupOf, groups, isUnused, pickable, selItems, visible } from "./devcache/models/model.ts";
import type { AiModel } from "./devcache/models/types.ts";

const DAY = 86_400;
const NOW = 1_800_000_000;

function model(name: string, source: AiModel["source"], bytes: number, daysAgo: number, extra: Partial<AiModel> = {}): AiModel {
  return {
    id: name,
    name,
    source,
    kind: "model",
    path: `C:\\x\\${name}`,
    store: "C:\\x",
    bytes,
    sharedBytes: 0,
    sharedWith: 0,
    files: 1,
    modified: NOW - daysAgo * DAY,
    lastUsed: NOW - daysAgo * DAY,
    truncated: false,
    owners: [],
    running: [],
    blocked: null,
    ...extra,
  };
}

const LIST = [
  model("small", "hugging-face", 10, 5),
  model("old-big", "hugging-face", 500, 200),
  model("llama3:8b", "ollama", 300, 100, { running: ["ollama.exe"] }),
  model("large-v3", "whisper", 50, 400),
  model("w.gguf", "file", 80, 1),
  model("locked", "lm-studio", 70, 10, { blocked: "contains-history" }),
];

test("groups follow the fixed order and collect the rest under other", () => {
  const g = groups(LIST);
  assert.deepEqual(
    g.map((x) => x.group),
    ["hugging-face", "ollama", "lm-studio", "other"],
  );
  assert.equal(g[0].bytes, 510);
  assert.deepEqual(g[1].running, ["ollama.exe"]);
  assert.equal(groupOf("torch"), "other");
  assert.deepEqual(groups([]), []);
});

test("the filter keeps models unused for 90 days, largest first", () => {
  assert.deepEqual(
    visible(LIST, true, NOW).map((m) => m.name),
    ["old-big", "llama3:8b", "large-v3"],
  );
  assert.equal(visible(LIST, false, NOW)[0].name, "old-big");
  assert.equal(isUnused(model("x", "file", 1, 0, { lastUsed: 0 }), NOW), false, "unknown is not unused");
});

test("nothing is pre-selected; blocked models and running apps lock the row", () => {
  const items = selItems(LIST);
  assert.ok(items.every((i) => i.level === "caution"));
  assert.equal(items.find((i) => i.id === "llama3:8b")?.locked, true);
  assert.equal(items.find((i) => i.id === "locked")?.locked, true);
  assert.equal(items.find((i) => i.id === "small")?.locked, false);
  assert.equal(pickable(LIST[0]), true);
});

test("last used reads in the largest whole unit", () => {
  assert.deepEqual(age(0, NOW), { unit: "unknown", n: 0 });
  assert.deepEqual(age(NOW - 3600, NOW), { unit: "today", n: 0 });
  assert.deepEqual(age(NOW - 12 * DAY, NOW), { unit: "days", n: 12 });
  assert.deepEqual(age(NOW - 95 * DAY, NOW), { unit: "months", n: 3 });
  assert.deepEqual(age(NOW - 800 * DAY, NOW), { unit: "years", n: 2 });
});
