<script lang="ts">
  import { goto } from '$app/navigation';
  import { fade, fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import {
    Button,
    Callout,
    ConfirmDialog,
    CopyValue,
    Dropdown,
    EmptyState,
    FilterBar,
    Icon,
    ListSkeleton,
    Status,
    applyFilters,
    errorMessage,
    pushToast,
    type ActiveFilter,
    type MenuItem,
    BrandMark,
    Segmented,
    matchBrandIcon
  } from '@aelytud/kronos-ui';
  import GameArt from '$lib/components/GameArt.svelte';
  import { BLOCKER_TEXT, parseScheduling } from '$lib/scheduling.js';
  import { gameOf } from '$lib/games.js';
  import { api } from '$lib/api/client.js';
  import { hasPerm, syncServerAlerts } from '$lib/state/session.svelte.js';
  import {
    formatMi,
    formatUptime,
    isTransitioning,
    statsView,
    primaryAddress,
    statusTone,
    bytesOf,
    coresOf,
    parseCpuMillicores,
    parseMemoryBytes,
    type ClusterNode,
    type NodesResponse,
    type Server,
    type ServerStats
  } from '$lib/types/halcyon.js';

  type Power = 'start' | 'stop' | 'restart' | 'kill';

  let servers = $state<Server[]>([]);
  let stats = $state<Record<string, ServerStats>>({});
  let loading = $state(true);
  let error = $state<string | null>(null);
  let search = $state('');
  let filters = $state<ActiveFilter[]>([]);
  let killTarget = $state<Server | null>(null);

  const canCreate = $derived(hasPerm('server.create'));
  function canPowerServer(srv: Server): boolean {
    return srv.myPermissions ? srv.myPermissions.includes('server.power') : hasPerm('server.power');
  }

  async function loadServers(): Promise<void> {
    error = null;
    try {
      servers = await api.get<Server[]>('/servers');
      syncServerAlerts(servers);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      loading = false;
    }
  }

  async function loadStats(): Promise<void> {
    const live = servers.filter((s) => s.status !== 'stopped' && s.status !== 'stopping');
    const results = await Promise.allSettled(live.map((s) => api.get<ServerStats>(`/servers/${s.id}/stats`)));
    const next: Record<string, ServerStats> = {};
    results.forEach((r, i) => r.status === 'fulfilled' && (next[live[i]!.id] = r.value));
    stats = next;
  }

  $effect(() => {
    void loadServers().then(loadStats);
    const t = setInterval(() => void loadServers().then(loadStats), 5000);
    return () => clearInterval(t);
  });

  const nodes = $derived([...new Set(servers.map((s) => s.activeNode || s.preferredNode).filter((n): n is string => Boolean(n)))]);
  const templates = $derived([...new Set(servers.map((s) => s.templateSlug))]);
  const fields = $derived([
    { key: 'status', label: 'Status', options: ['running', 'starting', 'stopping', 'stopped', 'degraded', 'failed'].map((v) => ({ value: v, label: v })) },
    { key: 'templateSlug', label: 'Template', options: templates.map((v) => ({ value: v, label: v })) },
    { key: 'node', label: 'Node', options: nodes.map((v) => ({ value: v, label: v })) },
    { key: 'ownerName', label: 'Owner' }
  ]);
  const filtered = $derived(
    applyFilters(
      servers,
      filters,
      (s, f) => (f === 'node' ? s.activeNode || s.preferredNode : (s as unknown as Record<string, unknown>)[f]),
      search,
      ['name', 'templateSlug', 'ownerName']
    )
  );

  const problems = $derived(servers.filter((s) => s.status === 'failed' || s.status === 'degraded').length);

  /** Power actions in flight: the button shows it at once, the status follows optimistically. */
  let pending = $state<Record<string, Power>>({});
  const VERB: Record<Power, string> = { start: 'Starting', stop: 'Stopping', restart: 'Restarting', kill: 'Killing' };

  async function power(srv: Server, action: Power): Promise<void> {
    killTarget = null;
    pending = { ...pending, [srv.id]: action };
    const optimistic = action === 'start' || action === 'restart' ? 'starting' : 'stopping';
    servers = servers.map((s) => (s.id === srv.id ? { ...s, status: optimistic } : s));
    try {
      const res = await api.post<Server>(`/servers/${srv.id}/power`, { action });
      servers = servers.map((s) => (s.id === srv.id ? res : s));
      pushToast({ title: `${VERB[action]} ${srv.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: `Could not ${action} ${srv.name}`, description: errorMessage(err), tone: 'danger' });
      void loadServers();
    } finally {
      const { [srv.id]: _, ...rest } = pending;
      pending = rest;
    }
  }

  // --- Cluster at a glance --------------------------------------------------------------------
  let clusterNodes = $state<ClusterNode[]>([]);
  async function loadNodes(): Promise<void> {
    try {
      clusterNodes = (await api.get<NodesResponse>('/nodes')).nodes;
    } catch {
      clusterNodes = [];
    }
  }
  $effect(() => {
    if (!hasPerm('server.view') && !hasPerm('server.create') && !hasPerm('node.select')) return;
    void loadNodes();
    const t = setInterval(() => void loadNodes(), 20_000);
    return () => clearInterval(t);
  });
  function nodeLoad(n: ClusterNode) {
    const cpuTotal = n.cpuAllocatableMilli || parseCpuMillicores(n.cpuCapacity);
    const memTotal = n.memoryAllocatableBytes || parseMemoryBytes(n.memoryCapacity);
    const cpu = n.cpuRequestedMilli ?? 0;
    const mem = n.memoryRequestedBytes ?? 0;
    return {
      cpuPct: cpuTotal ? Math.min(100, (cpu / cpuTotal) * 100) : 0,
      memPct: memTotal ? Math.min(100, (mem / memTotal) * 100) : 0,
      cpuFree: Math.max(0, cpuTotal - cpu),
      memFree: Math.max(0, memTotal - mem),
      cpuText: `${coresOf(cpu)} / ${coresOf(cpuTotal)}`,
      memText: `${bytesOf(mem)} / ${bytesOf(memTotal)}`,
      known: n.cpuRequestedMilli != null,
      servers: servers.filter((s) => s.activeNode === n.name && s.status !== 'stopped').length
    };
  }
  const roomiest = $derived.by(() => {
    let best: { cpu: number; mem: number } | null = null;
    for (const n of clusterNodes) {
      if (!n.ready) continue;
      const l = nodeLoad(n);
      if (l.known && (!best || l.cpuFree > best.cpu)) best = { cpu: l.cpuFree, mem: l.memFree };
    }
    return best;
  });

  function menuFor(srv: Server): MenuItem[] {
    const active = srv.status !== 'stopped';
    const stopping = srv.status === 'stopping';
    const allowPower = canPowerServer(srv);
    return [
      { label: 'Open console', onSelect: () => void goto(`/servers/${srv.id}`) },
      { label: 'Files', onSelect: () => void goto(`/servers/${srv.id}?tab=files`) },
      { label: 'Startup', onSelect: () => void goto(`/servers/${srv.id}?tab=startup`) },
      { separator: true },
      { label: 'Start', disabled: !allowPower || active, onSelect: () => void power(srv, 'start') },
      { label: 'Restart', disabled: !allowPower || !active || stopping, onSelect: () => void power(srv, 'restart') },
      { label: 'Stop', disabled: !allowPower || !active || stopping, onSelect: () => void power(srv, 'stop') },
      { label: 'Kill', danger: true, disabled: !allowPower || !active, onSelect: () => (killTarget = srv) }
    ];
  }

  // --- Landing: one featured server, the rest as covers; the dense list is one click away ----
  const VIEW_KEY = 'halcyon:view';
  let view = $state<'cards' | 'list'>(typeof localStorage !== 'undefined' && localStorage.getItem(VIEW_KEY) === 'list' ? 'list' : 'cards');
  function setView(v: string): void {
    view = v === 'list' ? 'list' : 'cards';
    localStorage.setItem(VIEW_KEY, view);
  }
  /** Live use as a share of the server's limits; null parts while it is not running. */
  const sv = (s: Server) => statsView(s, stats[s.id] ?? null);
  const busy = (s: Server) => sv(s).cpuPct ?? -1;
  /**
   * The banner cycles through the servers that are up, in a fixed order, so it never jumps
   * because another server briefly used more CPU. Hover or focus pauses it.
   */
  const heroList = $derived.by(() => {
    const up = servers.filter((s) => s.status !== 'stopped');
    return (up.length ? up : servers).slice().sort((a, b) => a.name.localeCompare(b.name));
  });
  let heroId = $state<string | null>(null);
  let heroPaused = $state(false);
  const heroIdx = $derived(Math.max(0, heroList.findIndex((s) => s.id === heroId)));
  const featured = $derived(heroList[heroIdx] ?? null);
  function heroGo(step: number): void {
    if (!heroList.length) return;
    heroId = heroList[(heroIdx + step + heroList.length) % heroList.length]!.id;
  }
  $effect(() => {
    if (heroList.length < 2 || heroPaused) return;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const t = setInterval(() => heroGo(1), 9000);
    return () => clearInterval(t);
  });
  const sorted = $derived(
    filtered.slice().sort((a, b) => Number(b.status !== 'stopped') - Number(a.status !== 'stopped') || busy(b) - busy(a) || a.name.localeCompare(b.name))
  );
  /** Status text for people: the scheduler's verdict becomes one plain sentence. */
  function said(msg: string | null | undefined): string {
    const p = parseScheduling(msg);
    return p ? `Can't start: ${BLOCKER_TEXT[p.blockers[0]!].replace(/\.$/, '').replace(/^\w/, (c) => c.toLowerCase())}.` : (msg ?? '');
  }
  const words: Record<string, string> = { running: 'Online', starting: 'Starting', stopping: 'Stopping', stopped: 'Asleep', degraded: 'Unhealthy', failed: 'Down', unknown: 'Unknown' };

  /** "3.2 / 6 GiB": one unit for both numbers keeps the bar label short. */
  function pair(usedMi: number, limitMi: number): string {
    const g = (mi: number) => (mi / 1024).toFixed(mi >= 10240 ? 0 : 1).replace(/\.0$/, '');
    return limitMi >= 1024 ? `${g(usedMi)} / ${g(limitMi)} GiB` : `${formatMi(usedMi)} / ${formatMi(limitMi)}`;
  }

  function pct(used: number, limit: number): number {
    return limit > 0 ? Math.min(100, (used / limit) * 100) : 0;
  }
</script>

{#snippet bar(label: string, used: number, limit: number, text: string)}
  {@const p = pct(used, limit)}
  <div class="sv-res">
    <div class="sv-res-head"><span>{label}</span><span class="sv-res-num">{text}</span></div>
    <div class="sv-track"><div class="sv-fill" class:is-warn={p >= 80} class:is-crit={p >= 95} style:width="{p}%"></div></div>
  </div>
{/snippet}

<div class="u-main-col">
  {#if featured && !loading}
    <div class="hl-top" class:has-nodes={clusterNodes.length > 0}>
      <section
        class="hl-hero"
        aria-roledescription="carousel"
        aria-label="Servers"
        onmouseenter={() => (heroPaused = true)}
        onmouseleave={() => (heroPaused = false)}
        onfocusin={() => (heroPaused = true)}
        onfocusout={() => (heroPaused = false)}
      >
        {#key featured.id}
          {@const fg = gameOf(featured.templateSlug)}
          <div class="hl-hero-art" in:fade={{ duration: 700 }} out:fade={{ duration: 700 }}>
            <div class="hl-hero-zoom"><GameArt name={fg.name} scene={fg.scene} art={fg.art} steam={fg.steam} seed={featured.id} dim={featured.status === 'stopped'} large /></div>
          </div>
        {/key}
        {#key featured.id}
          {@const fg = gameOf(featured.templateSlug)}
          {@const fst = stats[featured.id]}
          {@const fv = sv(featured)}
          {@const faddr = primaryAddress(featured)}
          <div class="hl-hero-body" in:fly={{ y: 14, duration: 520, delay: 180, easing: cubicOut }}>
            <h1>{featured.name}</h1>
            <p class="hl-hero-facts">
              <span class="hl-state" data-s={featured.status}>{words[featured.status] ?? featured.status}</span>
              <span>{fg.name}</span>
              {#if featured.activeNode}<span>on {featured.activeNode}</span>{/if}
              {#if fst?.startedAt}<span>up {formatUptime(fst.startedAt)}</span>{/if}
            </p>
            {#if featured.statusMessage && featured.status !== 'running' && featured.status !== 'stopped'}
              <p class="hl-hero-note">{said(featured.statusMessage)}</p>
            {/if}
            {#if faddr}<div class="hl-hero-addr"><span>Join at</span><CopyValue value={faddr} label="Copy address" /></div>{/if}
            <div class="hl-hero-actions">
              <Button variant="primary" icon="terminal" href={`/servers/${featured.id}`}>Open console</Button>
              {#if canPowerServer(featured)}
                {#if featured.status === 'stopped'}
                  <Button icon="play" loading={pending[featured.id] === 'start'} onclick={() => void power(featured, 'start')}>Start</Button>
                {:else}
                  <Button icon="refresh" loading={pending[featured.id] === 'restart'} disabled={featured.status === 'stopping' || featured.status === 'starting'} onclick={() => void power(featured, 'restart')}>Restart</Button>
                  <Button icon="stop" loading={pending[featured.id] === 'stop'} disabled={featured.status === 'stopping'} onclick={() => void power(featured, 'stop')}>Stop</Button>
                {/if}
              {/if}
            </div>
          </div>
          {#if fv.cpuPct !== null || fv.memoryMi !== null}
            <div class="hl-hero-stats" in:fade={{ duration: 400, delay: 300 }}>
              {#if fv.cpuPct !== null}{@render bar('CPU', fv.cpuPct, 100, `${fv.cpuPct} %`)}{/if}
              {#if fv.memoryMi !== null}{@render bar('Memory', fv.memoryMi, fv.memoryLimitMi, pair(fv.memoryMi, fv.memoryLimitMi))}{/if}
              <div class="sv-res"><div class="sv-res-head"><span>Disk</span><span class="sv-res-num">{featured.storageSizeGi} GiB volume</span></div></div>
            </div>
          {/if}
        {/key}
        {#if heroList.length > 1}
          <div class="hl-pager">
            <button type="button" class="hl-pager-arrow" aria-label="Previous server" onclick={() => heroGo(-1)}><Icon name="chevron-left" size={16} /></button>
            {#each heroList as s, i (s.id)}
              <button
                type="button"
                class="hl-dot"
                class:is-on={i === heroIdx}
                class:is-running={!heroPaused && i === heroIdx}
                aria-label="Show {s.name}"
                aria-current={i === heroIdx ? 'true' : undefined}
                title={s.name}
                onclick={() => (heroId = s.id)}
              ></button>
            {/each}
            <button type="button" class="hl-pager-arrow" aria-label="Next server" onclick={() => heroGo(1)}><Icon name="chevron-right" size={16} /></button>
          </div>
        {/if}
      </section>

      {#if clusterNodes.length}
        <aside class="hl-nodes" aria-label="Cluster nodes">
          <div class="hl-nodes-head">
            <h2>Cluster</h2>
            <a href="/nodes">Details</a>
          </div>
          <ul>
            {#each clusterNodes as n (n.name)}
              {@const l = nodeLoad(n)}
              <li class:is-down={!n.ready}>
                <div class="hl-node-name">
                  <span>{n.name}</span>
                  <span class="hl-node-meta">{n.ready ? `${l.servers} ${l.servers === 1 ? 'server' : 'servers'}` : 'not ready'}</span>
                </div>
                {#if l.known && n.ready}
                  <div class="hl-node-bar" title="CPU reserved: {l.cpuText}"><span>CPU</span><i><b style:width="{l.cpuPct}%" class:is-hot={l.cpuPct >= 90}></b></i><em>{Math.round(l.cpuPct)}%</em></div>
                  <div class="hl-node-bar" title="Memory reserved: {l.memText}"><span>Memory</span><i><b style:width="{l.memPct}%" class:is-hot={l.memPct >= 90}></b></i><em>{Math.round(l.memPct)}%</em></div>
                {/if}
              </li>
            {/each}
          </ul>
          {#if roomiest}
            <p class="hl-nodes-fit">Room for a new server up to <strong>{coresOf(roomiest.cpu)}</strong> and <strong>{bytesOf(roomiest.mem)}</strong>.</p>
          {/if}
        </aside>
      {/if}
    </div>
  {/if}
  <div class="hl-head">
    <h2>Your servers</h2>
    <div class="hl-head-right">
      <Segmented items={[{ value: 'cards', label: 'Covers' }, { value: 'list', label: 'List' }]} value={view} onchange={setView} />
      {#if canCreate}<Button variant="primary" icon="plus" shortcut="g n" href="/servers/new">Create server</Button>{/if}
    </div>
  </div>

  <div class="sv-body">
    {#if view === 'list'}
      <FilterBar {fields} bind:filters bind:search searchPlaceholder="Search name, template or owner" summary={`${filtered.length} of ${servers.length}`} />
    {/if}

    {#if error}
      <Callout tone="danger" word="Error">{error}</Callout>
    {/if}

    {#if loading}
      <ListSkeleton rows={4} />
    {:else if filtered.length === 0}
      <EmptyState
        title={servers.length ? 'No server matches' : 'No servers yet'}
        description={servers.length ? 'Change the search or remove a filter.' : 'Create one from a template or an imported Pterodactyl egg.'}
      >
        {#snippet action()}
          {#if canCreate && !servers.length}
            <Button variant="primary" icon="plus" href="/servers/new">Create server</Button>
          {/if}
        {/snippet}
      </EmptyState>
    {:else if view === 'cards'}
      <ul class="hl-grid">
        {#each sorted as srv (srv.id)}
          {@const g = gameOf(srv.templateSlug)}
          {@const v = sv(srv)}
          {@const addr = primaryAddress(srv)}
          <li class="hl-card" data-s={srv.status}>
            <a class="hl-cover" href={`/servers/${srv.id}`} aria-label={`Open ${srv.name}`}>
              <GameArt name={g.name} scene={g.scene} art={g.art} steam={g.steam} seed={srv.id} dim={srv.status === 'stopped'} />
            </a>
            <div class="hl-card-body">
              <div class="hl-card-title">
                <a href={`/servers/${srv.id}`}><strong>{srv.name}</strong></a>
                <span><span class="hl-state" data-s={srv.status}>{words[srv.status] ?? srv.status}</span> · {g.name} · {srv.activeNode || srv.preferredNode || 'any node'}</span>
              </div>
              <div class="hl-card-actions">
                {#if canPowerServer(srv)}
                  {#if srv.status === 'stopped'}
                    <Button size="sm" icon="play" loading={pending[srv.id] === 'start'} onclick={() => void power(srv, 'start')}>Start</Button>
                  {:else}
                    <Button size="sm" variant="ghost" icon="stop" loading={pending[srv.id] === 'stop'} disabled={srv.status === 'stopping'} onclick={() => void power(srv, 'stop')}>Stop</Button>
                  {/if}
                {/if}
                <Dropdown items={menuFor(srv)} align="end">
                  {#snippet trigger({ toggle })}
                    <Button size="sm" variant="ghost" icon="more" aria-label={`More actions for ${srv.name}`} onclick={toggle} />
                  {/snippet}
                </Dropdown>
              </div>
            </div>
            <div class="hl-card-foot">
              {#if addr}<CopyValue value={addr} label="Copy address" />{:else}<span class="u-muted">No public address</span>{/if}
              {#if v.cpuPct !== null && v.memoryMi !== null}
                <span class="hl-mini">{v.cpuPct} % CPU · {pair(v.memoryMi, v.memoryLimitMi)}</span>
              {:else if srv.status !== 'stopped' && (srv.statusMessage || srv.clusterWarning)}
                <span class="hl-mini hl-note">{said(srv.statusMessage) || srv.clusterWarning}</span>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else}
      <ul class="sv-list">
        {#each filtered as srv (srv.id)}
          {@const v = sv(srv)}
          {@const addr = primaryAddress(srv)}
          {@const logo = matchBrandIcon({ name: srv.templateSlug, slug: srv.templateSlug })}
          <li class="sv-row" data-status={srv.status}>
            <a class="sv-main" href={`/servers/${srv.id}`}>
              <span class="sv-glyph">{#if logo}<BrandMark icon={logo} size={18} />{:else}<GameArt name={gameOf(srv.templateSlug).name} scene={gameOf(srv.templateSlug).scene} art={gameOf(srv.templateSlug).art} steam={gameOf(srv.templateSlug).steam} seed={srv.id} />{/if}</span>
              <span class="sv-title">
                <strong>{srv.name}</strong>
                <span class="u-muted">{gameOf(srv.templateSlug).name} · {srv.activeNode || srv.preferredNode || 'auto'}{srv.ownerName ? ` · ${srv.ownerName}` : ''}</span>
              </span>
            </a>
            <div class="sv-addr">
              {#if addr}<CopyValue value={addr} />{:else}<span class="u-muted">No public address</span>{/if}
            </div>
            <div class="sv-stats">
              {#if v.cpuPct !== null && v.memoryMi !== null}
                {@render bar('CPU', v.cpuPct, 100, `${v.cpuPct} %`)}
                {@render bar('Memory', v.memoryMi, v.memoryLimitMi, pair(v.memoryMi, v.memoryLimitMi))}
              {:else}
                <span class="u-muted sv-off">{srv.status === 'stopped' ? 'Offline' : said(srv.statusMessage) || srv.clusterWarning || 'No live stats'}</span>
              {/if}
            </div>
            <div class="sv-state">
              <Status tone={statusTone(srv.status)} busy={isTransitioning(srv.status)}>{srv.status}</Status>
            </div>
            <div class="sv-actions">
              {#if canPowerServer(srv)}
                {#if srv.status === 'stopped'}
                  <Button size="sm" icon="play" loading={pending[srv.id] === 'start'} onclick={() => void power(srv, 'start')}>Start</Button>
                {:else}
                  <Button size="sm" variant="ghost" icon="refresh" loading={pending[srv.id] === 'restart'} disabled={srv.status === 'stopping' || srv.status === 'starting'} onclick={() => void power(srv, 'restart')}>Restart</Button>
                  <Button size="sm" variant="ghost" icon="stop" loading={pending[srv.id] === 'stop'} disabled={srv.status === 'stopping'} onclick={() => void power(srv, 'stop')}>Stop</Button>
                {/if}
              {/if}
              <Dropdown items={menuFor(srv)} align="end">
                {#snippet trigger({ toggle })}
                  <Button size="sm" variant="ghost" icon="more" aria-label={`More actions for ${srv.name}`} onclick={toggle} />
                {/snippet}
              </Dropdown>
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  </div>

  <ConfirmDialog
    open={Boolean(killTarget)}
    title={`Kill ${killTarget?.name ?? 'server'}?`}
    description="Stops the container at once, without saving the world. Use Stop unless the server hangs."
    confirmLabel="Kill"
    tone="danger"
    onclose={() => (killTarget = null)}
    onconfirm={() => killTarget && void power(killTarget, 'kill')}
  />
</div>

<style>
  .sv-body { padding: 0 var(--space-6) var(--space-8); display: flex; flex-direction: column; gap: var(--space-4); }

  /* Featured server */
  .hl-hero { position: relative; display: grid; grid-template-columns: minmax(0, 1fr) 300px; align-items: end; gap: var(--space-6); min-height: 300px; margin: var(--space-6) var(--space-6) 0; padding: 32px; border-radius: 18px; overflow: hidden; color: white; isolation: isolate; box-shadow: 0 0 0 1px var(--line-strong); }
  .hl-hero-art { position: absolute; inset: 0; z-index: -2; }
  .hl-hero::before { content: ''; position: absolute; inset: 0; z-index: -1; background: linear-gradient(90deg, rgb(0 0 0 / 0.72), rgb(0 0 0 / 0.25) 60%, rgb(0 0 0 / 0.45)), linear-gradient(0deg, rgb(0 0 0 / 0.55), transparent 55%); }
  .hl-hero h1 { margin: 0; font-size: 44px; font-weight: 650; line-height: 1.05; letter-spacing: -0.03em; }
  .hl-hero-facts { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 16px; margin: 8px 0 0; font-size: 14px; color: rgb(255 255 255 / 0.8); }
  .hl-hero-addr { display: flex; align-items: center; gap: 10px; margin-top: 16px; font-size: 13px; color: rgb(255 255 255 / 0.75); }
  .hl-hero-addr :global(.u-copy) { background: rgb(255 255 255 / 0.12); color: white; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.2); }
  .hl-hero-actions { display: flex; gap: 8px; margin-top: 20px; }
  .hl-hero-actions :global(.u-btn:not(.u-btn-primary)) { background: rgb(255 255 255 / 0.14); color: white; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.22); }
  /* Load straight on the picture, like the name: no box of its own. */
  .hl-hero-stats { display: flex; flex-direction: column; gap: 14px; text-shadow: 0 1px 8px rgb(0 0 0 / 0.6); }
  .hl-hero-stats .sv-res-head { font-size: 13px; }
  .hl-hero-stats .sv-res-head, .hl-hero-stats .sv-res-num { color: rgb(255 255 255 / 0.85); }
  .hl-hero-stats .sv-track { background: rgb(255 255 255 / 0.22); }




  /* Banner and cluster side by side */
  .hl-top { display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--space-4); margin: var(--space-6) var(--space-6) 0; }
  .hl-top.has-nodes { grid-template-columns: minmax(0, 1fr) 300px; }
  .hl-top .hl-hero { margin: 0; }
  .hl-hero-art { overflow: hidden; }
  .hl-hero-zoom { position: absolute; inset: 0; animation: hl-kenburns 18s ease-out both; }
  .hl-hero-zoom :global(.ga) { width: 100%; height: 100%; }
  @keyframes hl-kenburns { from { transform: scale(1.08) translateX(-1%); } to { transform: scale(1) translateX(0); } }
  .hl-hero-body, .hl-hero-stats { grid-row: 1; }
  .hl-hero-body { grid-column: 1; }
  .hl-hero-stats { grid-column: 2; }
  .hl-pager { position: absolute; right: 20px; top: 18px; display: flex; align-items: center; gap: 6px; padding: 4px 6px; border-radius: 999px; background: rgb(0 0 0 / 0.32); backdrop-filter: blur(6px); }
  .hl-pager-arrow { display: grid; place-items: center; width: 24px; height: 24px; border: 0; border-radius: 50%; background: none; color: rgb(255 255 255 / 0.85); cursor: pointer; }
  .hl-pager-arrow:hover { background: rgb(255 255 255 / 0.16); color: white; }
  .hl-dot { position: relative; width: 8px; height: 8px; padding: 0; border: 0; border-radius: 999px; background: rgb(255 255 255 / 0.4); cursor: pointer; overflow: hidden; transition: width 300ms var(--ease-out, ease), background-color 200ms ease; }
  .hl-dot:hover { background: rgb(255 255 255 / 0.7); }
  .hl-dot.is-on { width: 26px; background: rgb(255 255 255 / 0.4); }
  .hl-dot.is-on::after { content: ''; position: absolute; inset: 0; background: white; transform-origin: left; transform: scaleX(1); }
  .hl-dot.is-running::after { animation: hl-dot-fill 9s linear both; }
  @keyframes hl-dot-fill { from { transform: scaleX(0); } to { transform: scaleX(1); } }
  .hl-pager button:focus-visible { outline: 2px solid white; outline-offset: 2px; }
  @media (prefers-reduced-motion: reduce) { .hl-hero-zoom, .hl-dot.is-running::after { animation: none; } }

  .hl-nodes { display: flex; flex-direction: column; gap: 12px; padding: 18px; border-radius: 18px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); min-width: 0; }
  .hl-nodes-head { display: flex; align-items: baseline; justify-content: space-between; }
  .hl-nodes-head h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .hl-nodes-head a { font-size: 13px; color: var(--ink-muted); }
  .hl-nodes-head a:hover { color: var(--accent); }
  .hl-nodes ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 14px; overflow: auto; }
  .hl-nodes li { display: flex; flex-direction: column; gap: 5px; }
  .hl-nodes li.is-down { opacity: 0.6; }
  .hl-node-name { display: flex; justify-content: space-between; gap: 8px; font-variant-numeric: tabular-nums; font-size: 13px; }
  .hl-node-name span:first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .hl-node-meta { font-family: inherit; font-size: 13px; color: var(--ink-muted); white-space: nowrap; }
  .hl-node-bar { display: grid; grid-template-columns: 52px 1fr 40px; align-items: center; gap: 10px; font-size: 13px; color: var(--ink-muted); }
  .hl-node-bar i { height: 4px; border-radius: 2px; background: var(--data-track, var(--bg-300)); overflow: hidden; }
  .hl-node-bar b { display: block; height: 100%; background: var(--accent); transition: width 500ms var(--ease-out, ease); }
  .hl-node-bar b.is-hot { background: var(--danger); }
  .hl-node-bar em { font-style: normal; text-align: right; font-variant-numeric: tabular-nums; color: var(--ink-muted); }
  .hl-nodes-fit { margin: auto 0 0; padding-top: 12px; border-top: 1px solid var(--line); font-size: 13px; color: var(--ink-muted); }
  .hl-nodes-fit strong { color: var(--ink); font-variant-numeric: tabular-nums; font-weight: 600; }
  @media (max-width: 1100px) { .hl-top.has-nodes { grid-template-columns: minmax(0, 1fr); } }
  .hl-head { display: flex; align-items: center; gap: var(--space-4); margin: var(--space-8) var(--space-6) var(--space-4); }
  .hl-head h2 { margin: 0; font-size: 20px; line-height: 28px; font-weight: 600; }
  /* Status as a coloured word: no capsule, no dot. */
  .hl-state { font: inherit; color: var(--success); }
  .hl-state[data-s='stopped'] { color: var(--ink-muted); }
  .hl-state[data-s='degraded'], .hl-state[data-s='starting'], .hl-state[data-s='stopping'] { color: var(--warning); }
  .hl-state[data-s='failed'] { color: var(--danger); }
  .hl-hero .hl-state { color: color-mix(in srgb, var(--success) 75%, white); }
  .hl-hero .hl-state[data-s='stopped'] { color: rgb(255 255 255 / 0.7); }
  .hl-hero .hl-state[data-s='degraded'], .hl-hero .hl-state[data-s='starting'], .hl-hero .hl-state[data-s='stopping'] { color: color-mix(in srgb, var(--warning) 75%, white); }
  .hl-hero .hl-state[data-s='failed'] { color: color-mix(in srgb, var(--danger) 75%, white); }
  .hl-hero-note { margin: 8px 0 0; font-size: 13px; color: rgb(255 255 255 / 0.85); }
  .hl-note { overflow: hidden; text-overflow: ellipsis; max-width: 100%; }
  .hl-head-right { display: flex; align-items: center; gap: var(--space-3); margin-left: auto; }

  .hl-grid { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: var(--space-4); }
  .hl-card { display: flex; flex-direction: column; border-radius: 14px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); overflow: hidden; transition: box-shadow 140ms ease, transform 140ms ease; }
  .hl-card:hover { box-shadow: inset 0 0 0 1px var(--ink-subtle), 0 12px 28px -18px rgb(0 0 0 / 0.4); transform: translateY(-1px); }
  .hl-cover { position: relative; display: block; aspect-ratio: 16 / 9; overflow: hidden; }
  .hl-cover :global(.ga) { transition: transform 400ms ease, filter 240ms ease; }
  .hl-card:hover .hl-cover :global(.ga) { transform: scale(1.04); }
  .hl-cover:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .hl-card-body { display: flex; align-items: flex-start; justify-content: space-between; gap: 8px; padding: 12px 12px 4px 14px; }
  .hl-card-title { display: flex; flex-direction: column; min-width: 0; }
  .hl-card-title a { color: var(--ink); text-decoration: none; }
  .hl-card-title a:hover { text-decoration: underline; }
  .hl-card-title span { font-size: 12px; color: var(--ink-muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .hl-card-actions { display: flex; gap: 2px; flex: none; }
  /* Address on its own line (it may be a long hostname), the load under it. */
  .hl-card-foot { display: flex; flex-direction: column; align-items: flex-start; gap: 4px; min-width: 0; padding: 6px 12px 12px 14px; }
  .hl-card-foot :global(.u-copy) { max-width: 100%; }
  .hl-mini { font-size: 12px; color: var(--ink-muted); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .hl-card[data-s='stopped'] .hl-card-title strong { color: var(--ink-muted); }

  @media (max-width: 960px) {
    .hl-hero { grid-template-columns: 1fr; min-height: 300px; padding: 24px; }
  }
  .sv-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; border: 1px solid var(--line-strong); border-radius: var(--radius-lg); background: var(--bg-100); overflow: hidden; }
  .sv-row {
    position: relative;
    display: grid;
    grid-template-columns: minmax(200px, 1.2fr) minmax(220px, auto) minmax(320px, 2.4fr) 110px auto;
    align-items: center;
    gap: var(--space-6);
    padding: var(--space-3) var(--space-4);
    border-top: 1px solid var(--line);
    transition: background-color 120ms ease;
  }
  .sv-row:first-child { border-top: 0; }
  .sv-row:hover { background: var(--bg-200); }
  .sv-main { display: flex; align-items: center; gap: var(--space-3); min-width: 0; color: inherit; text-decoration: none; }
  .sv-main::after { content: ''; position: absolute; inset: 0; }
  .sv-main:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; border-radius: var(--radius-sm); }
  .sv-glyph { display: grid; place-items: center; width: 36px; height: 36px; flex: none; overflow: hidden; border-radius: var(--radius-md); background: var(--bg-000); box-shadow: inset 0 0 0 1px var(--line-strong); color: var(--ink-muted); font-size: 13px; font-weight: 600; text-transform: capitalize; }
  .sv-title { display: flex; flex-direction: column; min-width: 0; }
  .sv-title strong { font-weight: 600; }
  .sv-title span { font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sv-addr, .sv-actions, .sv-stats { position: relative; z-index: 1; }
  .sv-stats { display: grid; grid-template-columns: repeat(2, 1fr); gap: var(--space-3); }
  .sv-off { grid-column: 1 / -1; font-size: 13px; }
  .sv-res { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .sv-res-num { font-family: var(--font-figure); font-variant-numeric: tabular-nums; color: var(--ink); }
  .sv-res-head { display: flex; justify-content: space-between; gap: var(--space-2); font-size: 11px; color: var(--ink-muted); white-space: nowrap; }
  .sv-track { height: 4px; border-radius: 2px; background: var(--bg-300); overflow: hidden; }
  .sv-fill { height: 100%; background: var(--accent); transition: width 400ms ease; }
  .sv-fill.is-warn { background: var(--warning); }
  .sv-fill.is-crit { background: var(--danger); }
  .sv-state { display: flex; flex-direction: column; gap: 2px; }
  .sv-actions { display: flex; gap: var(--space-1); justify-content: flex-end; }
  @media (max-width: 1100px) {
    .sv-row { grid-template-columns: 1fr auto; }
    .sv-addr, .sv-stats { grid-column: 1 / -1; }
    .sv-state { grid-row: 1; grid-column: 2; }
    .sv-actions { grid-column: 1 / -1; justify-content: flex-start; }
  }
</style>
