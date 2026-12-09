<script lang="ts">
  // A category icon on a soft tile of its own color (category.ts): the glyph that
  // lets a list of junk kinds or tools be scanned by color. Without a tone it falls
  // back to the neutral tile, so guidance rows sit quietly next to colored ones.
  import { TONE_ICON, toneVar, type Tone } from "../category";
  import Icon from "./Icon.svelte";

  let {
    tone,
    icon,
    size = 18,
    box = 34,
    title = "",
  }: {
    tone: Tone | null;
    /** Glyph; defaults to the tone's own. */
    icon?: string;
    size?: number;
    /** Side of the tile in px. */
    box?: number;
    title?: string;
  } = $props();

  const glyph = $derived(icon ?? (tone ? TONE_ICON[tone] : "file"));
</script>

<span
  class="badge"
  class:neutral={!tone}
  style:--b="{box}px"
  style:--ink={tone ? `var(${toneVar(tone)}-ink)` : undefined}
  style:--soft={tone ? `var(${toneVar(tone)}-soft)` : undefined}
  data-tone={tone ?? undefined}
>
  <Icon name={glyph} {size} {title} />
</span>

<style>
  .badge {
    flex: none;
    display: grid;
    place-items: center;
    width: var(--b);
    height: var(--b);
    border-radius: calc(var(--b) * 0.28);
    background: var(--soft);
    color: var(--ink);
  }
  .neutral {
    background: var(--surface-2);
    color: var(--text-muted);
  }
</style>
