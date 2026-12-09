// Category colors and glyphs: what kind of space a row holds (Windows system junk,
// browser caches, chat apps, developer caches...) shown as an icon in its own color,
// the same color and glyph on every page. Pure (tested in category.test.ts): the
// views read the tone of a rule, a rule pack, a Quick clean row or a tool here, and
// IconBadge / Icon paint it from the `--cat-*` theme tokens (theme.ts).

import type { RowId } from "./quick/model.ts";
import type { View } from "./state.svelte";

export const TONES = [
  "system",
  "browser",
  "chat",
  "media",
  "dev",
  "build",
  "ai",
  "games",
  "updates",
  "duplicates",
  "files",
  "health",
  "hardware",
] as const;

export type Tone = (typeof TONES)[number];

/** The glyph (Icon.svelte name) of each category. */
export const TONE_ICON: Record<Tone, string> = {
  system: "screen",
  browser: "globe",
  chat: "chat",
  media: "film",
  dev: "devcache",
  build: "hammer",
  ai: "brain",
  games: "gamepad",
  updates: "package",
  duplicates: "duplicates",
  files: "file",
  health: "health",
  hardware: "cpu",
};

/** CSS variable of a tone's color (`--cat-dev`). */
export const toneVar = (tone: Tone): string => `--cat-${tone}`;

/** Rule `category` values of the rule packs (rules/*.toml) to a tone. */
const CATEGORY_TONE: Record<string, Tone> = {
  system: "system",
  browser: "browser",
  chat: "chat",
  media: "media",
  "ai-agent": "ai",
  "ai-app": "ai",
  "ai-ide": "ai",
  "llm-runtime": "ai",
  "ml-cache": "ai",
  ide: "dev",
  editor: "dev",
  "package-manager": "dev",
  toolchain: "dev",
  sdk: "dev",
  tool: "dev",
  "game-engine": "games",
  gpu: "games",
};

/** Rule pack ids to a tone (the Junk files pack headers). */
const PACK_TONE: Record<string, Tone> = {
  "windows-system": "system",
  browsers: "browser",
  "chat-apps": "chat",
  "ai-tools": "ai",
  "ide-editors": "dev",
  "package-managers": "dev",
  "game-engines": "games",
  "gpu-shader-cache": "games",
};

/** Tone of a rule: its category, else its pack, else plain files. */
export function ruleTone(category: string | null | undefined, packId?: string | null): Tone {
  return (category && CATEGORY_TONE[category]) || (packId && PACK_TONE[packId]) || "files";
}

/** Tone of a rule pack. A pack this map does not know takes the tone most of its
 * rules share (`categories`), so a new pack still gets a fitting color. */
export function packTone(packId: string, categories: string[] = []): Tone {
  const known = PACK_TONE[packId];
  if (known) return known;
  const count = new Map<Tone, number>();
  for (const c of categories) {
    const tone = CATEGORY_TONE[c];
    if (tone) count.set(tone, (count.get(tone) ?? 0) + 1);
  }
  let best: Tone = "files";
  let most = 0;
  for (const [tone, n] of count) if (n > most) [best, most] = [tone, n];
  return best;
}

/** Quick clean rows: the tone (bar segment and icon color) and glyph of each. Rows
 * that are guidance, not a kind of space, have no tone and stay neutral. */
export const QUICK_ROW: Record<RowId, { tone: Tone | null; icon: string }> = {
  junk: { tone: "system", icon: "trash" },
  "junk-caution": { tone: "system", icon: "trash" },
  dev: { tone: "dev", icon: "devcache" },
  advice: { tone: "files", icon: "analyze" },
  empty: { tone: "files", icon: "folder" },
  links: { tone: "files", icon: "link" },
  dupes: { tone: "duplicates", icon: "duplicates" },
  large: { tone: "files", icon: "drive" },
  more: { tone: "files", icon: "zoom" },
  bin: { tone: "system", icon: "trash" },
  guide: { tone: null, icon: "shield" },
  admin: { tone: null, icon: "lock" },
};

/** Zalo's folders (Zalo page): the chats are chat data, ZaloPC holds the photos and
 * videos opened in chats, the program and its updater are installed software. */
export const ZALO_FOLDER: Record<"data" | "downloads" | "app" | "updater", { tone: Tone; icon: string }> = {
  data: { tone: "chat", icon: "chat" },
  downloads: { tone: "media", icon: "film" },
  app: { tone: "updates", icon: "apps" },
  updater: { tone: "updates", icon: "package" },
};

/** Old & large lists: big files, files untouched for years, old installers. */
export const OLD_LARGE_LIST: Record<"large" | "stale" | "installers", { tone: Tone; icon: string }> = {
  large: { tone: "files", icon: "drive" },
  stale: { tone: "files", icon: "clock" },
  installers: { tone: "updates", icon: "package" },
};

/** What a program left behind (Programs, Junk tab), by kind. Leftover update
 * downloads are installers; the rest is plain files the program writes. */
export const PROGRAM_JUNK: Record<"cache" | "crash" | "log" | "temp" | "update", { tone: Tone; icon: string }> = {
  cache: { tone: "files", icon: "data" },
  crash: { tone: "files", icon: "file" },
  log: { tone: "files", icon: "tasks" },
  temp: { tone: "files", icon: "clock" },
  update: { tone: "updates", icon: "package" },
};

/** Tools (the Tools page cards): one tone each, by the kind of space or check. */
export const TOOL_TONE: Partial<Record<View, Tone>> = {
  clean: "system",
  devcache: "dev",
  duplicates: "duplicates",
  programs: "updates",
  oldlarge: "files",
  tidy: "files",
  zalo: "chat",
  startup: "system",
  health: "health",
  hardware: "hardware",
  monitor: "hardware",
};
