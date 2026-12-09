<script lang="ts">
  // DevCache → AI models: downloaded models one row each, grouped by where they
  // live, largest first. Nothing is pre-selected; removing goes Planner →
  // SafetyGate → Executor into the quarantine. Models of a running Ollama, LM Studio
  // or GPT4All cannot be ticked (the app is never closed for the user).
  import { formatCount, formatSize } from "../../format";
  import { intlLocale, t } from "../../i18n.svelte";
  import { expert, fail } from "../../state.svelte";
  import { reasonText } from "../../clean/state.svelte";
  import { devApi } from "../../devcache/api";
  import { dev } from "../../devcache/state.svelte";
  import { age, groups, pickable, selItems, visible } from "../../devcache/models/model";
  import { confirmModels, loadModels, models, removeModels } from "../../devcache/models/state.svelte";
  import type { AiModel } from "../../devcache/models/types";
  import { needsAck, sanitize, summarize, toggle as toggleId, type SelSummary } from "../../selection";
  import ConfirmTotals from "../ConfirmTotals.svelte";
  import GroupCheck from "../GroupCheck.svelte";
  import Icon from "../Icon.svelte";
  import SelectionBar from "../SelectionBar.svelte";

  const loc = $derived(intlLocale());
  const now = Math.floor(Date.now() / 1000);

  $effect(() => {
    if (!models.report && !models.loading && !models.error && !dev.running) void loadModels();
  });

  const r = $derived(models.report);
  const shown = $derived(visible(r?.models ?? [], models.unusedOnly, now));
  const grouped = $derived(groups(shown));
  const items = $derived(selItems(r?.models ?? []));
  const shownItems = $derived(selItems(shown));
  const picked = $derived(sanitize(items, models.picked, expert()));
  const pickedModels = $derived((r?.models ?? []).filter((m) => picked.includes(m.id)));
  const summary = $derived(summarize(items, picked, expert()));
  let ack = $state(false);
  let scope = $state<HTMLElement | null>(null);

  const setPicked = (ids: string[]) => (models.picked = ids);
  const toggle = (m: AiModel) => (models.picked = toggleId(items, picked, m.id, expert()));

  /** The confirmation repeats the plan's own numbers (shared Ollama layers counted once). */
  const confirmSummary = $derived<SelSummary>(
    models.confirm
      ? { ...summary, count: models.confirm.models, bytes: models.confirm.bytes, byLevel: [{ level: "caution", count: models.confirm.models, bytes: models.confirm.bytes }] }
      : summary,
  );

  function sourceLabel(m: AiModel): string | null {
    if (m.source === "hugging-face" || m.source === "ollama" || m.source === "lm-studio") return null;
    return t(`mdl-source-${m.source}`);
  }
  function usedText(m: AiModel): string {
    const a = age(m.lastUsed, now);
    return a.unit === "today" || a.unit === "unknown" ? t(`mdl-used-${a.unit}`) : t(`mdl-used-${a.unit}`, { n: a.n });
  }
  function blockedText(code: string): string {
    return reasonText(code);
  }
  async function ask() {
    ack = false;
    await confirmModels(picked);
  }
  async function go() {
    if (!models.confirm || models.confirm.running.length || (needsAck(confirmSummary) && !ack)) return;
    await removeModels(picked);
  }
  const close = () => (models.confirm = null);
</script>

<div class="card dc-card">
  <div class="dc-row top">
    <span class="lead"><Icon name="package" size={20} /></span>
    <p class="dc-grow intro">{t("mdl-intro")}</p>
  </div>
  <div class="dc-row actions">
    <label class="filter dc-small" title={t("mdl-unused-hint")}>
      <input type="checkbox" bind:checked={models.unusedOnly} data-models-unused />{t("mdl-unused")}
    </label>
    <span class="dc-grow"></span>
    <button class="btn" onclick={() => loadModels()} disabled={models.loading || !!dev.running} data-effect title={t("mdl-rescan-hint")}>
      <Icon name="refresh" size={16} />{t("mdl-rescan")}
    </button>
    {#if models.loading}<button class="btn ghost" onclick={() => devApi.cancel().catch(fail)}>{t("clean-cancel")}</button>{/if}
  </div>
</div>

{#if models.loading}
  <div class="card dc-loading" aria-live="polite"><Icon name="search" size={22} /><span>{t("mdl-loading")}</span></div>
{:else if models.error}
  <div class="card dc-loading" role="alert">
    <Icon name="alert" size={22} /><span class="dc-grow">{t("mdl-error", { message: models.error })}</span>
    <button class="btn" onclick={() => loadModels()}><Icon name="refresh" size={16} />{t("mdl-retry")}</button>
  </div>
{:else if r}
  <div class="dc-scope" bind:this={scope}>
    {#if r.models.length}
      <div class="card dc-note">
        <Icon name="info" size={18} />
        <span class="dc-small">{t("mdl-summary", { count: r.models.length, size: formatSize(r.totalBytes, loc) })}</span>
        {#if r.cancelled}<span class="dc-warn dc-small">{t("clean-was-cancelled")}</span>{/if}
      </div>
    {/if}

    {#each grouped as g (g.group)}
      <div class="card dc-card grp" data-models-group={g.group}>
        <div class="dc-row">
          <GroupCheck items={shownItems} group={g.group} {picked} onchange={setPicked} expert={expert()} name={t(`mdl-group-${g.group}`)} busy={!!dev.running} />
          <h2>{t(`mdl-group-${g.group}`)}</h2>
          <span class="dc-grow"></span>
          <b class="num">{formatSize(g.bytes, loc)}</b>
        </div>
        {#if g.running.length}
          <p class="dc-warn dc-small"><Icon name="alert" size={14} />{t("mdl-running", { apps: g.running.join(", ") })}</p>
        {/if}
        <ul class="dc-list">
          {#each g.models as m (m.id)}
            <li class="dc-item" class:off={!pickable(m)} data-model={m.name}>
              <label title={m.blocked ? blockedText(m.blocked) : m.name}>
                <input type="checkbox" checked={picked.includes(m.id)} disabled={!pickable(m) || !!dev.running} onchange={() => toggle(m)} aria-label={m.name} />
              </label>
              <div class="body">
                <div class="dc-row name">
                  <strong class="ellipsis" title={m.name}>{m.name}</strong>
                  {#if sourceLabel(m)}<span class="dc-badge">{sourceLabel(m)}</span>{/if}
                  {#if m.kind !== "model"}<span class="dc-badge">{t(`mdl-kind-${m.kind}`)}</span>{/if}
                </div>
                <p class="muted dc-small mono ellipsis" title={m.path}>{m.path}</p>
                <p class="muted dc-small" title={t("mdl-used-hint")}>{usedText(m)}</p>
                {#if m.sharedWith > 0}
                  <p class="dc-small shared">{t("mdl-shared", { count: m.sharedWith, size: formatSize(m.sharedBytes, loc) })}</p>
                {/if}
                {#if m.blocked}<p class="dc-small dc-warn"><Icon name="lock" size={13} />{blockedText(m.blocked)}</p>{/if}
              </div>
              <div class="dc-size">
                <b class="num">{formatSize(m.bytes, loc)}{m.truncated ? "+" : ""}</b>
                <span class="muted dc-small">{t("clean-files", { count: formatCount(m.files, loc) })}</span>
                <button class="btn ghost icon" onclick={() => devApi.reveal(m.path).catch(fail)} title={t("dev-reveal")} aria-label={`${t("dev-reveal")}: ${m.name}`}><Icon name="reveal" size={14} /></button>
              </div>
            </li>
          {/each}
        </ul>
      </div>
    {:else}
      {#if r.models.length}
        <div class="card dc-loading">
          <Icon name="check" size={22} /><span class="dc-grow">{t("mdl-none-filtered")}</span>
          <button class="btn" onclick={() => (models.unusedOnly = false)}>{t("mdl-show-all")}</button>
        </div>
      {:else}
        <div class="card dc-card empty">
          <div class="dc-row"><Icon name="check" size={22} /><strong>{t("mdl-none")}</strong></div>
          {#if r.stores.length}
            <p class="muted dc-small">{t("mdl-none-searched")}</p>
            <ul class="stores dc-small mono">
              {#each r.stores as s (s.path)}<li class="ellipsis" title={s.path}>{s.path}</li>{/each}
            </ul>
          {/if}
        </div>
      {/if}
    {/each}

    {#if r.models.length}
      <SelectionBar
        items={shownItems}
        all={items}
        {picked}
        onchange={setPicked}
        expert={expert()}
        busy={!!dev.running}
        {scope}
        primary
        noLevels
        action={{ label: (count, size) => t("mdl-remove-n", { count, size }), hint: t("mdl-remove-hint"), icon: "trash", danger: true, testid: "models", run: ask }}
      />
    {/if}
  </div>
{/if}

{#if models.confirm}
  {@const p = models.confirm}
  <div class="dc-backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && close()} onkeydown={(e) => e.key === "Escape" && close()}>
    <div class="dc-dialog card" role="alertdialog" aria-modal="true" aria-labelledby="models-confirm-title">
      <h2 id="models-confirm-title"><Icon name="trash" size={20} />{t("mdl-confirm-title")}</h2>
      <p>{t("mdl-confirm-body", { count: p.models, size: formatSize(p.bytes, loc) })}</p>
      <ul class="dc-confirm-list">
        {#each pickedModels as m (m.id)}
          <li><span class="dc-badge caution">{t("clean-level-caution")}</span><span class="ellipsis" title={m.path}>{m.name}</span><span class="num">{formatSize(m.bytes, loc)}</span></li>
        {/each}
      </ul>
      {#if p.keptShared > 0}<p class="dc-small muted">{t("mdl-confirm-shared", { size: formatSize(p.keptShared, loc) })}</p>{/if}
      {#if p.refused.length}<p class="dc-small dc-warn"><Icon name="alert" size={14} />{t("mdl-confirm-refused", { count: p.refused.length })}</p>{/if}
      {#if p.running.length}<p class="dc-small dc-warn" role="alert"><Icon name="alert" size={14} />{t("mdl-confirm-running", { apps: p.running.join(", ") })}</p>{/if}
      <ConfirmTotals summary={confirmSummary} bind:ack />
      <p class="muted dc-small">{t("clean-confirm-note")}</p>
      <footer>
        <button class="btn" onclick={close}>{t("delete-cancel")}</button>
        <button class="btn danger" onclick={go} disabled={!p.models || p.running.length > 0 || (needsAck(confirmSummary) && !ack)} data-effect data-models-go><Icon name="trash" size={16} />{t("mdl-confirm-go")}</button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .dc-scope {
    display: contents;
  }
  .dc-card p {
    margin: 4px 0 0;
  }
  .top {
    align-items: flex-start;
  }
  .lead {
    color: var(--text-muted);
    padding-top: 2px;
  }
  .intro {
    margin: 0;
  }
  .actions {
    margin-top: 10px;
  }
  .filter {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    cursor: pointer;
  }
  .grp h2 {
    margin: 0;
  }
  .body {
    min-width: 0;
  }
  .name {
    flex-wrap: nowrap;
    min-width: 0;
  }
  .shared {
    color: var(--text-muted);
  }
  .off {
    opacity: 0.75;
  }
  .dc-size .btn {
    margin-top: 2px;
  }
  .stores {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    color: var(--text-muted);
  }
</style>
