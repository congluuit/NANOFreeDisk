// Category colors and glyphs: every rule category and pack of rules/*.toml has a
// tone, every tone a glyph Icon.svelte draws and a theme token, and every token keeps
// 3:1 against the surfaces in every preset (icons are non-text graphics).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

import {
  OLD_LARGE_LIST,
  PROGRAM_JUNK,
  QUICK_ROW,
  TONES,
  TONE_ICON,
  TOOL_TONE,
  ZALO_FOLDER,
  packTone,
  ruleTone,
  toneVar,
} from "./category.ts";
import { TOOLS } from "./nav.ts";
import { ROW_COLOR } from "./quick/select.ts";
import { EDITABLE_TOKENS, PRESETS, contrast, paletteVars } from "./theme.ts";

const root = new URL("../../../../", import.meta.url);
const iconSource = readFileSync(new URL("apps/nanofreedisk/src/lib/components/Icon.svelte", root), "utf8");
const drawn = (name: string) => new RegExp(`^\\s*"?${name}"?: "M`, "m").test(iconSource);

const packs = readdirSync(new URL("rules/", root))
  .filter((f) => f.endsWith(".toml"))
  .map((f) => readFileSync(new URL(`rules/${f}`, root), "utf8"));
const field = (text: string, key: string) => [...text.matchAll(new RegExp(`^${key}\\s*=\\s*"([^"]+)"`, "gm"))].map((m) => m[1]);

test("every rule category and pack of the rule packs has a tone", () => {
  for (const text of packs) {
    const [packId] = field(text, "id");
    const categories = field(text, "category");
    assert.notEqual(packTone(packId), "files", `pack ${packId}`);
    for (const c of categories) assert.notEqual(ruleTone(c), "files", `category ${c} of ${packId}`);
  }
});

test("rules fall back to their pack, then to plain files", () => {
  assert.equal(ruleTone("browser", "windows-system"), "browser");
  assert.equal(ruleTone("something-new", "browsers"), "browser");
  assert.equal(ruleTone(null, null), "files");
  assert.equal(ruleTone("something-new"), "files");
});

test("an unknown pack takes the tone most of its rules share", () => {
  assert.equal(packTone("new-pack", ["ide", "ai-agent", "package-manager"]), "dev");
  assert.equal(packTone("new-pack", ["llm-runtime", "ml-cache"]), "ai");
  assert.equal(packTone("new-pack", []), "files");
  assert.equal(packTone("browsers", ["system"]), "browser");
});

test("every glyph a category uses is drawn", () => {
  const glyphs = [
    ...Object.values(TONE_ICON),
    ...Object.values(QUICK_ROW).map((r) => r.icon),
    ...Object.values(ZALO_FOLDER).map((r) => r.icon),
    ...Object.values(OLD_LARGE_LIST).map((r) => r.icon),
    ...Object.values(PROGRAM_JUNK).map((r) => r.icon),
  ];
  for (const g of glyphs) assert.ok(drawn(g), `Icon.svelte has no "${g}"`);
});

test("every tone is a theme token with a label in both languages", () => {
  const en = readFileSync(new URL("locales/en/app.ftl", root), "utf8");
  const vi = readFileSync(new URL("locales/vi/app.ftl", root), "utf8");
  for (const tone of TONES) {
    const token = toneVar(tone).slice(2);
    assert.ok((EDITABLE_TOKENS as readonly string[]).includes(token), token);
    assert.match(en, new RegExp(`^token-${token} = `, "m"));
    assert.match(vi, new RegExp(`^token-${token} = `, "m"));
  }
});

test("Quick clean bar segments and row icons share the row's category color", () => {
  for (const [id, r] of Object.entries(QUICK_ROW)) {
    assert.equal(ROW_COLOR[id as keyof typeof ROW_COLOR], r.tone ? toneVar(r.tone) : undefined, id);
  }
  // the rows that can be ticked always have a color in the bar
  for (const id of ["junk", "dev", "advice", "empty", "links", "junk-caution"] as const) assert.ok(ROW_COLOR[id], id);
});

test("every tool card has a category color", () => {
  for (const c of TOOLS) assert.ok(TOOL_TONE[c.id], c.id);
});

test("category colors keep 3:1 against the surfaces in every preset", () => {
  for (const [id, p] of Object.entries(PRESETS)) {
    const v = paletteVars(p.colors, p.dark);
    for (const tone of TONES) {
      const k = toneVar(tone).slice(2);
      const ink = v[`${k}-ink`];
      for (const [bg, name] of [
        [v[`${k}-soft`], "soft"],
        [p.colors.surface, "surface"],
        [p.colors["surface-2"], "surface-2"],
      ] as const) {
        assert.ok(contrast(ink, bg) >= 3, `${id} ${k} icon on ${name}: ${contrast(ink, bg).toFixed(2)}`);
      }
      // the bar segment itself, on the card
      assert.ok(contrast(p.colors[k as keyof typeof p.colors], p.colors.surface) >= 3, `${id} ${k} segment`);
    }
  }
});
