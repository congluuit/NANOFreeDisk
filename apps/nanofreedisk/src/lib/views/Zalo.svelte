<script lang="ts">
  // Zalo (docs/ZALO.md): how much space Zalo takes and where each folder lives,
  // moving its folders to another drive behind a directory junction (and back),
  // and cleaning what Zalo downloads or builds again by itself through the Clean
  // pipeline's `zalo.*` rules. Received files are shown, never touched.
  import { pickFolder } from "../api";
  import { clean, cleanable, impactText, levelOf, runClean, scanJunk } from "../clean/state.svelte";
  import { formatCount, formatSize } from "../format";
  import { intlLocale, t } from "../i18n.svelte";
  import { currentOs, hasFeature } from "../platform";
  import { app, expert } from "../state.svelte";
  import {
    barParts,
    canMoveBack,
    canMoveOut,
    defaultDest,
    defaultJunkPicks,
    destDrives,
    driveLetter,
    driveOfPath,
    orderedFolders,
    overallProgress,
    pickedBytes,
    targetOf,
    totals,
    zaloRules,
  } from "../zalo/model";
  import { cancelMove, checkPlan, loadZalo, revealPath, runMove, zl } from "../zalo/state.svelte";
  import type { FolderKind, FolderOutcome, Issue, ZaloFolder } from "../zalo/types";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import { ZALO_FOLDER } from "../category";
  import Icon from "../components/Icon.svelte";
  import IconBadge from "../components/IconBadge.svelte";
  import StatCard from "../components/StatCard.svelte";

  const loc = $derived(intlLocale());
  const size = (b: number) => formatSize(b, loc);
  const os = $derived(currentOs(app.info?.os));
  const canClean = $derived(hasFeature(os, "clean"));

  $effect(() => {
    if (!zl.status && !zl.loading && !zl.error) void loadZalo();
  });
  $effect(() => {
    if (canClean && !clean.scan && !clean.scanning && !clean.running) void scanJunk();
  });

  const status = $derived(zl.status);
  const folders = $derived(status ? orderedFolders(status) : []);
  const sum = $derived(status ? totals(status) : null);
  const sysDrive = $derived(driveLetter(status?.systemDrive) || "C:");
  const movable = $derived(folders.filter(canMoveOut));
  const targets = $derived(destDrives(zl.drives ?? []));
  const destDrive = $derived(driveOfPath(zl.drives ?? [], zl.dest));
  const blockers = $derived(zl.plan?.blockers ?? []);
  const warnings = $derived(zl.plan?.warnings ?? []);
  const ready = $derived(!!zl.plan && !blockers.length && zl.plan.items.length > 0 && (!warnings.length || zl.acceptRemovable));
  const busy = $derived(!!zl.moving);

  // junk: the `zalo.*` rules of the last Clean scan
  const rules = $derived(zaloRules(clean.scan?.rules).filter((r) => cleanable(r, expert())));
  const kept = $derived((clean.scan?.rules ?? []).filter((r) => r.ruleId.startsWith("zalo.") && r.level === "protected"));
  $effect(() => {
    if (clean.scan && zl.junkPicked === null) zl.junkPicked = defaultJunkPicks(rules);
  });
  const junkPicked = $derived((zl.junkPicked ?? []).filter((id) => rules.some((r) => r.ruleId === id)));
  const junkBytes = $derived(rules.filter((r) => junkPicked.includes(r.ruleId)).reduce((s, r) => s + r.bytes, 0));
  const safeBytes = $derived(rules.filter((r) => r.level === "safe").reduce((s, r) => s + r.bytes, 0));
  const junkRunning = $derived(rules.flatMap((r) => r.running).filter((n, i, a) => a.indexOf(n) === i));

  const name = (k: FolderKind) => t(`zl-folder-${k}`);

  function togglePick(k: FolderKind) {
    zl.picked = zl.picked.includes(k) ? zl.picked.filter((x) => x !== k) : [...zl.picked, k];
    void checkPlan();
  }
  function toggleJunk(id: string) {
    const now = zl.junkPicked ?? [];
    zl.junkPicked = now.includes(id) ? now.filter((x) => x !== id) : [...now, id];
  }

  let destTimer: ReturnType<typeof setTimeout> | undefined;
  function onDestInput() {
    clearTimeout(destTimer);
    zl.acceptRemovable = false;
    destTimer = setTimeout(() => void checkPlan(), 350);
  }
  function chooseDrive(root: string) {
    const d = targets.find((x) => x.root === root);
    if (!d) return;
    zl.dest = defaultDest(d);
    zl.acceptRemovable = false;
    void checkPlan();
  }
  async function browse() {
    const picked = await pickFolder(t("zl-dest-pick-title"));
    if (picked) {
      zl.dest = picked;
      zl.acceptRemovable = false;
      void checkPlan();
    }
  }

  /** Issue text with the folder's name and sizes filled in. */
  function issueText(i: Issue): string {
    return t(`zl-issue-${i.code}`, {
      name: i.folder ? name(i.folder) : "",
      path: i.path ?? "",
      need: size(i.need ?? 0),
      have: size(i.have ?? 0),
      names: i.names.join(", "),
      drive: driveLetter(i.path),
    });
  }

  function reasonText(o: FolderOutcome): string {
    const code = o.code ?? "";
    for (const key of [`zl-reason-${code}`, `zl-issue-${code}`]) {
      const text = t(key, { name: name(o.kind), path: "", need: "", have: "", names: "", drive: "" });
      if (text !== key) return text;
    }
    return o.message ?? code;
  }

  function linkHint(f: ZaloFolder): string {
    return t("zl-moved-hint", { kind: t(f.linkKind === "symlink" ? "zl-link-symlink" : "zl-link-junction"), target: f.target ?? "" });
  }

  const confirmDetail = $derived.by(() => {
    // where each folder ends up (where it is now is on the page)
    const c = zl.confirm;
    if (!c || !status) return "";
    return c.kinds
      .map((k) => status.folders.find((f) => f.kind === k))
      .filter((f): f is ZaloFolder => !!f)
      .map((f) => `${name(f.kind)}: ${c.back ? f.path : targetOf(zl.dest.trim(), f.kind)}`)
      .join("\n");
  });

  function askBack(f: ZaloFolder) {
    zl.confirm = { back: true, kinds: [f.kind] };
  }

  const progressText = $derived.by(() => {
    const p = zl.progress;
    if (!p) return t("zl-preparing");
    const done = p.phase === "copy" || p.phase === "verify" ? ` ${size(p.done)} / ${size(p.total)}` : "";
    return `${t(`zl-phase-${p.phase}`)}${done}`;
  });

  const junkConfirmDetail = $derived(
    rules
      .filter((r) => junkPicked.includes(r.ruleId))
      .map((r) => `${ruleTitle(r.ruleId)}: ${size(r.bytes)}`)
      .join("\n"),
  );

  function ruleTitle(id: string): string {
    const key = `zl-rule-${id.slice("zalo.".length).replace(/\./g, "-")}`;
    const text = t(key);
    return text === key ? id : text;
  }

  async function cleanJunk() {
    zl.junkConfirm = false;
    const ids = [...junkPicked];
    if (!ids.length) return;
    await runClean(ids, expert(), false);
    zl.junkPicked = null;
    void loadZalo();
  }
</script>

<section class="page zalo">
  <header class="page-head">
    <div>
      <h1>{t("zl-title")}</h1>
      <p>{t("zl-intro")}</p>
    </div>
    <div class="page-actions">
      <button class="btn ghost" onclick={() => loadZalo()} disabled={zl.loading || busy} title={t("zl-refresh-hint")} data-zl-refresh>
        <Icon name="refresh" size={16} />{t("zl-refresh")}
      </button>
    </div>
  </header>

  {#if zl.loading && !status}
    <div class="card state"><Icon name="search" size={22} /><span>{t("zl-loading")}</span></div>
  {:else if zl.error && !status}
    <div class="card state error" role="alert">
      <Icon name="alert" size={22} />
      <span class="grow">{t("zl-error", { error: zl.error })}</span>
      <button class="btn" onclick={() => loadZalo()}><Icon name="refresh" size={16} />{t("zl-retry")}</button>
    </div>
  {:else if status && !status.found}
    <div class="card state" data-zl-none>
      <Icon name="chat" size={22} />
      <div>
        <strong>{t("zl-not-found")}</strong>
        <p class="muted small">{t("zl-not-found-hint")}</p>
      </div>
    </div>
  {:else if status && sum}
    {#if status.running.length}
      <div class="card notice caution" role="status" data-zl-running>
        <Icon name="alert" size={18} />
        <span class="grow">{t("zl-running", { names: status.running.join(", ") })}</span>
        <button class="btn" onclick={() => loadZalo()} disabled={zl.loading || busy}><Icon name="refresh" size={16} />{t("zl-running-recheck")}</button>
      </div>
    {/if}

    {#each status.recovered.filter((r) => r.result === "needsAttention" || r.result === "unreadable") as r (r.folder)}
      <div class="card notice danger" role="alert">
        <Icon name="alert" size={18} />
        <span class="grow">{t("zl-attention", { name: name(r.folder), link: r.link ?? r.journal ?? "", target: r.target ?? "" })}</span>
      </div>
    {/each}

    <div class="stats">
      <StatCard label={t("zl-stat-total")} value={size(sum.all)} tone="accent" data-zl-total />
      <StatCard label={t("zl-stat-system", { drive: sysDrive })} value={size(sum.system)} tone={sum.system ? "caution" : "safe"} />
      <StatCard label={t("zl-stat-elsewhere")} value={size(sum.elsewhere)} />
      {#if canClean}
        <StatCard label={t("zl-stat-junk")} value={clean.scan ? size(safeBytes) : null} tone="safe" hint={t("zl-stat-junk-hint")} />
      {/if}
    </div>

    <section class="block" aria-labelledby="zl-folders">
      <h2 id="zl-folders">{t("zl-folders-title")}</h2>
      <div class="card list">
        {#each folders as f (f.kind)}
          {@const bar = barParts(f.parts)}
          <div class="folder" data-zl-folder={f.kind}>
            <div class="pick">
              {#if status.canMove && canMoveOut(f)}
                <input type="checkbox" checked={zl.picked.includes(f.kind)} onchange={() => togglePick(f.kind)} disabled={busy} aria-label={t("zl-pick-folder", { name: name(f.kind) })} />
              {/if}
            </div>
            <div class="body">
              <div class="line">
                <IconBadge tone={ZALO_FOLDER[f.kind].tone} icon={ZALO_FOLDER[f.kind].icon} size={15} box={26} />
                <strong>{name(f.kind)}</strong>
                {#if f.placement === "linked"}
                  <span class="tag safe" title={linkHint(f)}><Icon name="link" size={12} />{t("zl-moved-to", { drive: driveLetter(f.drive) })}</span>
                {:else if f.placement === "broken"}
                  <span class="tag danger" title={t("zl-broken-hint", { target: f.target ?? "" })}><Icon name="alert" size={12} />{t("zl-broken")}</span>
                {:else}
                  <span class="tag" class:caution={f.onSystemDrive}>{t("zl-on-drive", { drive: driveLetter(f.drive) || sysDrive })}</span>
                {/if}
                <span class="grow"></span>
                <b class="num">{f.truncated ? `${t("zl-at-least")} ` : ""}{size(f.bytes)}</b>
              </div>
              <p class="muted small desc">{t(`zl-folder-${f.kind}-hint`)}</p>
              <div class="path small">
                <span class="mono ellipsis" title={f.path}>{f.path}</span>
                <button class="btn ghost icon" onclick={() => revealPath(f.target && f.placement === "linked" ? f.target : f.path)} title={t("zl-reveal")} aria-label={t("zl-reveal")}><Icon name="reveal" size={14} /></button>
              </div>
              {#if f.placement === "linked" && f.target}
                <p class="muted small mono ellipsis" title={linkHint(f)}>{t("zl-link-to", { target: f.target })}</p>
              {:else if f.placement === "broken"}
                <p class="small warn">{t("zl-broken-hint", { target: f.target ?? "" })}</p>
              {/if}
              {#if f.hasLinks && f.placement === "local"}
                <p class="small warn">{t("zl-has-links")}</p>
              {/if}
              {#if bar.length && f.bytes > 0}
                <div class="parts" role="img" aria-label={bar.map((p) => `${t(`zl-part-${p.id}`)} ${size(p.bytes)}`).join(", ")}>
                  {#each bar as p, i (p.id)}
                    <span class="seg s{i}" style:flex-grow={Math.max(p.bytes, f.bytes / 200)}></span>
                  {/each}
                </div>
                <ul class="legend small">
                  {#each bar as p, i (p.id)}
                    <li><span class="sw s{i}"></span>{t(`zl-part-${p.id}`)} <span class="muted num">{size(p.bytes)}</span></li>
                  {/each}
                </ul>
              {/if}
            </div>
            <div class="acts">
              {#if status.canMove && canMoveBack(f)}
                <button class="btn" onclick={() => askBack(f)} disabled={busy} title={t("zl-move-back-hint", { drive: sysDrive, from: driveLetter(f.drive) })} data-zl-back={f.kind}>
                  <Icon name="undo" size={16} />{t("zl-move-back", { drive: sysDrive })}
                </button>
              {/if}
            </div>
          </div>
        {/each}
        {#if status.received}
          {@const r = status.received}
          <div class="folder received" data-zl-received>
            <div class="pick"><Icon name="lock" size={16} /></div>
            <div class="body">
              <div class="line">
                <strong>{t("zl-received")}</strong>
                <span class="tag">{t("zl-received-tag")}</span>
                <span class="grow"></span>
                <b class="num">{size(r.bytes)}</b>
              </div>
              <p class="muted small desc">{t("zl-received-hint", { count: formatCount(r.files, loc) })}</p>
              <div class="path small">
                <span class="mono ellipsis" title={r.path}>{r.path}</span>
                <button class="btn ghost icon" onclick={() => revealPath(r.path)} title={t("zl-reveal")} aria-label={t("zl-reveal")}><Icon name="reveal" size={14} /></button>
              </div>
            </div>
            <div class="acts"></div>
          </div>
        {/if}
      </div>
    </section>

    <section class="block" aria-labelledby="zl-move">
      <h2 id="zl-move">{t("zl-move-title")}</h2>
      <div class="card move">
        <p class="lead">{t("zl-move-intro")}</p>
        {#if !status.canMove}
          <p class="muted small">{t("zl-move-only-windows")}</p>
        {:else if zl.moving}
          {@const p = zl.progress}
          <div class="progress" role="status" aria-live="polite" data-zl-progress>
            <div class="line">
              <strong>
                {#if p}{t(zl.moving.back ? "zl-progress-back-title" : "zl-progress-title", { name: name(p.folder), index: p.index, count: p.count })}{:else}{t("zl-preparing")}{/if}
              </strong>
              <span class="grow"></span>
              <span class="muted small num">{progressText}</span>
            </div>
            <div class="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(overallProgress(p) * 100)} aria-label={t("zl-progress-label")}>
              <span style:width={`${Math.round(overallProgress(p) * 100)}%`}></span>
            </div>
            <div class="line">
              <span class="muted small grow">{zl.cancelling ? t("zl-cancelling") : t("zl-keep-closed")}</span>
              <button class="btn" onclick={cancelMove} disabled={zl.cancelling} data-zl-cancel><Icon name="x" size={16} />{t("zl-cancel")}</button>
            </div>
          </div>
        {:else if !movable.length}
          <p class="muted"><Icon name="check" size={16} /> {t("zl-nothing-movable")}</p>
        {:else}
          <div class="form">
            <label class="field">
              <span class="label">{t("zl-drive")}</span>
              <select value={destDrive?.root ?? ""} onchange={(e) => chooseDrive(e.currentTarget.value)} data-zl-drive>
                {#if !destDrive || !targets.some((d) => d.root === destDrive.root)}<option value="" disabled>{t("zl-drive-other")}</option>{/if}
                {#each targets as d (d.root)}
                  <option value={d.root}>{t(d.kind === "removable" ? "zl-drive-option-removable" : "zl-drive-option", { drive: driveLetter(d.root), label: d.label || driveLetter(d.root), free: size(d.available) })}</option>
                {/each}
              </select>
            </label>
            <label class="field dest">
              <span class="label">{t("zl-dest")}</span>
              <span class="row">
                <input class="mono" type="text" bind:value={zl.dest} oninput={onDestInput} spellcheck="false" data-zl-dest />
                <button class="btn" onclick={browse} type="button"><Icon name="folder" size={16} />{t("zl-dest-pick")}</button>
              </span>
              {#if zl.picked.length && zl.dest.trim()}
                <span class="muted small">{t("zl-dest-note", { example: targetOf(zl.dest.trim(), zl.picked[0]) })}</span>
              {/if}
            </label>
          </div>

          {#if zl.planning && !zl.plan}
            <p class="muted small">{t("zl-checking")}</p>
          {:else if zl.plan}
            {#if blockers.length}
              <ul class="issues" data-zl-blockers>
                {#each blockers as i, n (n)}
                  <li class="warn small"><Icon name="alert" size={14} />{issueText(i)}</li>
                {/each}
              </ul>
            {/if}
            {#each warnings as w, n (n)}
              <div class="removable small">
                <p><Icon name="usb" size={14} /> {t("zl-removable-warn", { drive: driveLetter(w.path) })}</p>
                <label class="ack"><input type="checkbox" bind:checked={zl.acceptRemovable} />{t("zl-removable-accept")}</label>
              </div>
            {/each}
            {#if !blockers.length && zl.plan.items.length}
              <p class="small ok">{t("zl-ready", { size: size(zl.plan.bytes), dest: zl.dest.trim(), drive: sysDrive })}</p>
            {/if}
          {/if}

          <div class="line go">
            <span class="grow"></span>
            <button
              class="btn primary"
              disabled={!ready || zl.planning || busy}
              onclick={() => (zl.confirm = { back: false, kinds: [...zl.picked] })}
              data-zl-move
            >
              <Icon name="drive" size={16} />{t("zl-move-button", { size: size(pickedBytes(status, zl.picked)), drive: driveLetter(destDrive?.root ?? zl.dest) })}
            </button>
          </div>
        {/if}

        {#if zl.last && zl.last.outcomes.length && !zl.moving}
          <div class="result" data-zl-result>
            <h3>{t("zl-result-title")}</h3>
            <ul>
              {#each zl.last.outcomes as o (o.kind)}
                <li class="small" class:warn={!o.ok}>
                  <Icon name={o.ok ? "check" : "alert"} size={14} />
                  {#if o.ok}{t("zl-outcome-ok", { name: name(o.kind), size: size(o.bytes) })}{:else}{t("zl-outcome-failed", { name: name(o.kind), reason: reasonText(o) })}{/if}
                  {#if o.leftover}<span class="muted"> {t("zl-outcome-leftover", { path: o.leftover })}</span>{/if}
                </li>
              {/each}
            </ul>
          </div>
        {/if}
      </div>
    </section>

    {#if canClean}
      <section class="block" aria-labelledby="zl-junk">
        <h2 id="zl-junk">{t("zl-junk-title")}</h2>
        <div class="card junk">
          <p class="lead">{t("zl-junk-intro")}</p>
          {#if !clean.scan}
            <p class="muted small"><Icon name="search" size={14} /> {t("zl-junk-scanning")}</p>
          {:else if !rules.length}
            <p class="muted"><Icon name="check" size={16} /> {t("zl-junk-none")}</p>
          {:else}
            {#if junkRunning.length}
              <p class="small warn"><Icon name="alert" size={14} />{t("clean-close-first", { apps: junkRunning.join(", ") })}</p>
            {/if}
            <ul class="rules">
              {#each rules as r (r.ruleId)}
                <li data-zl-rule={r.ruleId}>
                  <label class="rule">
                    <input type="checkbox" checked={junkPicked.includes(r.ruleId)} onchange={() => toggleJunk(r.ruleId)} disabled={!!clean.running} />
                    <span class="body">
                      <span class="line">
                        <strong>{ruleTitle(r.ruleId)}</strong>
                        <span class="tag {levelOf(r)}">{t(`clean-level-${levelOf(r)}`)}</span>
                        <span class="grow"></span>
                        <b class="num">{size(r.bytes)}</b>
                      </span>
                      <span class="muted small">{impactText(r)}</span>
                    </span>
                  </label>
                </li>
              {/each}
            </ul>
            {#each kept as k (k.ruleId)}
              <p class="muted small kept"><Icon name="lock" size={13} /> {t("zl-kept")} {impactText(k)}</p>
            {/each}
            <div class="line go">
              <button class="btn ghost" onclick={() => (app.view = "clean")}><Icon name="open" size={16} />{t("zl-junk-open-clean")}</button>
              <span class="grow"></span>
              {#if clean.running}<span class="muted small">{t("zl-junk-running")}</span>{/if}
              <button class="btn primary" disabled={!junkPicked.length || !!clean.running || busy} onclick={() => (zl.junkConfirm = true)} data-zl-clean>
                <Icon name="clean" size={16} />{t("zl-junk-go", { size: size(junkBytes) })}
              </button>
            </div>
          {/if}
        </div>
      </section>
    {/if}
  {/if}
</section>

{#if zl.confirm && status}
  {@const c = zl.confirm}
  {@const bytes = pickedBytes(status, c.kinds)}
  {#if c.back}
    {@const f = status.folders.find((x) => x.kind === c.kinds[0])}
    <ConfirmDialog
      title={t("zl-back-confirm-title", { name: name(c.kinds[0]), drive: sysDrive })}
      body={t("zl-back-confirm-body", { size: size(bytes), drive: sysDrive, from: driveLetter(f?.drive) })}
      detail={confirmDetail}
      confirm={t("zl-back-confirm-go")}
      icon="undo"
      danger={false}
      onconfirm={() => runMove(true, c.kinds)}
      oncancel={() => (zl.confirm = null)}
    />
  {:else}
    <ConfirmDialog
      title={t("zl-confirm-title", { drive: driveLetter(destDrive?.root ?? zl.dest) })}
      body={t("zl-confirm-body", { size: size(bytes) })}
      detail={confirmDetail}
      confirm={t("zl-confirm-go")}
      icon="drive"
      danger={false}
      onconfirm={() => runMove(false, c.kinds)}
      oncancel={() => (zl.confirm = null)}
    />
  {/if}
{/if}

{#if zl.junkConfirm}
  <ConfirmDialog
    title={t("zl-junk-confirm-title")}
    body={t("clean-confirm-body", { size: size(junkBytes), rules: junkPicked.length })}
    detail={junkConfirmDetail}
    confirm={t("clean-confirm-go")}
    icon="clean"
    onconfirm={cleanJunk}
    oncancel={() => (zl.junkConfirm = false)}
  />
{/if}

<style>
  .zalo {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .zalo > :global(*) {
    flex-shrink: 0;
  }
  .zalo > .page-head {
    margin-bottom: 0;
  }
  .stats {
    margin: 0;
  }
  h2 {
    margin: 0 0 8px;
    font-size: 1.02em;
  }
  h3 {
    margin: 0 0 6px;
    font-size: 0.95em;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .line {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .state {
    display: flex;
    gap: 12px;
    align-items: center;
    padding: 16px;
    color: var(--text-muted);
  }
  .state strong {
    color: var(--text);
  }
  .state p {
    margin: 4px 0 0;
  }
  .state.error {
    color: var(--text);
    border-color: var(--danger);
  }
  .notice {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 10px 16px;
  }
  .notice.caution {
    background: var(--risk-caution-soft);
    border-color: var(--risk-caution);
  }
  .notice.danger {
    background: var(--danger-soft);
    border-color: var(--danger);
  }
  .list {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .folder {
    display: grid;
    grid-template-columns: 22px minmax(0, 1fr) auto;
    gap: 12px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--border);
  }
  .folder:last-child {
    border-bottom: none;
  }
  .folder.received {
    background: var(--surface-2);
  }
  .pick {
    padding-top: 2px;
    color: var(--text-muted);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .desc,
  .body p {
    margin: 0;
  }
  .path {
    display: flex;
    gap: 4px;
    align-items: center;
    min-width: 0;
    color: var(--text-muted);
  }
  .tag :global(svg) {
    margin-right: 3px;
  }
  .warn {
    display: flex;
    gap: 6px;
    align-items: center;
    color: var(--risk-caution-ink);
  }
  .ok {
    color: var(--risk-safe-ink);
    margin: 10px 0 0;
  }
  .acts {
    display: flex;
    align-items: flex-start;
  }
  /* one hue, graded by size: the biggest part is the strongest */
  .parts {
    display: flex;
    gap: 2px;
    height: 8px;
    margin-top: 6px;
    border-radius: 4px;
    overflow: hidden;
    background: var(--surface-2);
  }
  .seg {
    flex-basis: 0;
    min-width: 3px;
  }
  .s0 {
    background: var(--accent);
  }
  .s1 {
    background: color-mix(in srgb, var(--accent) 68%, var(--surface-2));
  }
  .s2 {
    background: color-mix(in srgb, var(--accent) 45%, var(--surface-2));
  }
  .s3 {
    background: color-mix(in srgb, var(--accent) 28%, var(--surface-2));
  }
  .s4 {
    background: color-mix(in srgb, var(--text-muted) 35%, var(--surface-2));
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    list-style: none;
    margin: 4px 0 0;
    padding: 0;
  }
  .legend li {
    display: flex;
    gap: 5px;
    align-items: center;
  }
  .sw {
    width: 9px;
    height: 9px;
    border-radius: 2px;
    flex: none;
  }
  .move,
  .junk {
    padding: 16px;
  }
  .lead {
    margin: 0 0 14px;
    max-width: 72ch;
  }
  .form {
    display: grid;
    grid-template-columns: minmax(180px, 260px) minmax(0, 1fr);
    gap: 12px;
    align-items: start;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .label {
    font-weight: 600;
    font-size: 0.9em;
  }
  .row {
    display: flex;
    gap: 8px;
  }
  select,
  .field input {
    padding: 7px 9px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--text);
    min-width: 0;
  }
  .field input {
    flex: 1;
  }
  .issues {
    list-style: none;
    margin: 12px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .removable {
    margin-top: 12px;
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    background: var(--risk-caution-soft);
  }
  .removable p {
    display: flex;
    gap: 6px;
    align-items: center;
    margin: 0 0 6px;
  }
  .ack {
    display: flex;
    gap: 8px;
    align-items: center;
    font-weight: 600;
  }
  .go {
    margin-top: 14px;
  }
  .progress {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .progress .bar {
    height: 8px;
  }
  .result {
    margin-top: 16px;
    padding-top: 12px;
    border-top: 1px solid var(--border);
  }
  .result ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .result li {
    display: flex;
    gap: 6px;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .rules {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  .rules li + li {
    border-top: 1px solid var(--border);
  }
  .rule {
    display: grid;
    grid-template-columns: 22px minmax(0, 1fr);
    gap: 10px;
    padding: 10px 12px;
    cursor: pointer;
  }
  .rule:hover {
    background: var(--hover);
  }
  .rule input {
    margin-top: 3px;
  }
  .kept {
    display: flex;
    gap: 6px;
    align-items: baseline;
    margin: 10px 0 0;
  }
  @media (max-width: 720px) {
    .form {
      grid-template-columns: 1fr;
    }
    .folder {
      grid-template-columns: 22px minmax(0, 1fr);
    }
    .acts {
      grid-column: 2;
    }
  }
</style>
