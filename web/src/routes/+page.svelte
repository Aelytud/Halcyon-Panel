<script lang="ts">
  import { pollVisible } from '$lib/poll.js';
  import { goto } from '$app/navigation';
  import { fade } from 'svelte/transition';
  import {
    Button,
    CapacityBar,
    Progress,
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
  import { hasAnyPerm, hasPerm, isAccessLoaded, refreshNodes, syncServerAlerts } from '$lib/state/session.svelte.js';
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

  /**
   * After a power action the server keeps its new state ("starting") until the backend reports
   * something other than the state it left, or 20 s pass. Without this the next poll briefly
   * puts the old state back and the card flickers.
   */
  let expect = $state<Record<string, { from: string; shown: Server['status']; until: number }>>({});

  async function loadServers(): Promise<void> {
    error = null;
    try {
      const next = await api.get<Server[]>('/servers');
      const now = Date.now();
      servers = next.map((s) => {
        const e = expect[s.id];
        if (!e) return s;
        if (now < e.until && s.status === e.from) return { ...s, status: e.shown };
        delete expect[s.id];
        return s;
      });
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
    results.forEach((r, i) => {
      const id = live[i]!.id;
      if (r.status === 'fulfilled') next[id] = r.value;
      else if (stats[id]) next[id] = stats[id]; // one failed poll must not blank the numbers
    });
    stats = next;
  }

  $effect(() => {
    return pollVisible(async () => {
      await loadServers();
      if (!error) await loadStats();
    }, 5000);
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
    expect = { ...expect, [srv.id]: { from: action === 'restart' ? 'running' : srv.status, shown: optimistic, until: Date.now() + 20_000 } };
    servers = servers.map((s) => (s.id === srv.id ? { ...s, status: optimistic } : s));
    try {
      const res = await api.post<Server>(`/servers/${srv.id}/power`, { action });
      servers = servers.map((s) => (s.id === srv.id ? (res.status === srv.status ? { ...res, status: optimistic } : res) : s));
      pushToast({ title: `${VERB[action]} ${srv.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: `Could not ${action} ${srv.name}`, description: errorMessage(err), tone: 'danger' });
      const { [srv.id]: _e, ...restExpect } = expect;
      expect = restExpect;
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
      clusterNodes = (await refreshNodes()).nodes;
    } catch {
      clusterNodes = [];
    }
  }
  $effect(() => {
    if (!isAccessLoaded() || !hasAnyPerm('server.view', 'server.create', 'node.select')) return;
    return pollVisible(loadNodes, 20_000);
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
  let featuredId = $state<string | null>(null);
  $effect(() => {
    if (featuredId && servers.some((s) => s.id === featuredId)) return;
    const byName = servers.slice().sort((a, b) => a.name.localeCompare(b.name));
    featuredId = (byName.find((s) => s.status !== 'stopped') ?? byName[0])?.id ?? null;
  });
  let paused = $state(false);
  let hovered = $state(false);
  let focused = $state(false);
  const rotation = $derived(servers.slice().sort((a,b) => a.name.localeCompare(b.name)));
  const index = $derived(rotation.findIndex(s => s.id === featuredId));
  function advance(delta: number) {
    if (rotation.length) featuredId = rotation[(index + delta + rotation.length) % rotation.length]!.id;
  }
  $effect(() => {
    if (rotation.length < 2 || paused || hovered || focused || loading) return;
    const timer = window.setInterval(() => {
      if (!document.hidden && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) advance(1);
    }, 9000);
    return () => window.clearInterval(timer);
  });
  const featured = $derived(servers.find((s) => s.id === featuredId) ?? null);
  /** By name only: a card never moves because it was started or got busier. */
  const sorted = $derived(filtered.slice().sort((a, b) => a.name.localeCompare(b.name)));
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

{#snippet toggle(srv: Server, size: 'sm' | 'md')}
  <!-- One button that turns from Start into Stop in place: same slot, same width, nothing moves. -->
  {@const off = srv.status === 'stopped'}
  <span class="hl-toggle" class:is-sm={size === 'sm'}>
    {#if off}
      <Button {size} icon="play" loading={pending[srv.id] === 'start'} onclick={() => void power(srv, 'start')}>Start</Button>
    {:else}
      <Button {size} variant={size === 'sm' ? 'ghost' : undefined} icon="stop" loading={pending[srv.id] === 'stop'} disabled={srv.status === 'stopping'} onclick={() => void power(srv, 'stop')}>Stop</Button>
    {/if}
  </span>
{/snippet}

{#snippet bar(label: string, used: number, limit: number, text: string)}
  <Progress {label} value={pct(used, limit)} meta={text} live />
{/snippet}

<div class="u-main-col">
  {#if featured && !loading}
    <div class="hl-top" class:has-nodes={clusterNodes.length > 0}>
      <section class="hl-hero" aria-label={featured.name} aria-roledescription="carousel" data-key-scope
        onmouseenter={() => hovered = true} onmouseleave={() => hovered = false}
        onfocusin={() => focused = true} onfocusout={() => focused = false}>
        {#if rotation.length > 1}
          <div class="hl-hero-bar">
            <div class="hl-switcher" role="group" aria-label="Switch featured server">
              {#each rotation as s (s.id)}
                <button
                  type="button"
                  class="hl-sw-item"
                  class:is-active={s.id === featured.id}
                  aria-pressed={s.id === featured.id}
                  onclick={() => (featuredId = s.id)}
                >
                  <span class="hl-sw-dot" data-s={s.status} aria-hidden="true"></span>
                  <span class="hl-sw-name">{s.name}</span>
                </button>
              {/each}
            </div>
            <button
              type="button"
              class="hl-sw-play"
              aria-label={paused ? 'Resume rotation' : 'Pause rotation'}
              title={paused ? 'Resume auto-switch' : 'Pause auto-switch'}
              onclick={() => (paused = !paused)}
            >
              <Icon name={paused ? 'play' : 'pause'} size={13} />
            </button>
          </div>
        {/if}
        {#key featured.id}
          {@const fg = gameOf(featured.templateSlug)}
          <div class="hl-hero-art" in:fade={{ duration: 300 }}>
            <GameArt name={fg.name} scene={fg.scene} art={fg.art} steam={fg.steam} seed={featured.id} dim={featured.status === 'stopped'} large />
          </div>
        {/key}
        {#key featured.id}
          {@const fg = gameOf(featured.templateSlug)}
          {@const fst = stats[featured.id]}
          {@const fv = sv(featured)}
          {@const faddr = primaryAddress(featured)}
          <div class="hl-hero-body">
            <h1>{featured.name}</h1>
            <p class="hl-hero-facts">
              <span class="hl-state" data-s={featured.status}>{words[featured.status] ?? featured.status}</span>
              <span>{fg.name}</span>
              {#if featured.activeNode}<span>on {featured.activeNode}</span>{/if}
              {#if fst?.startedAt}<span>up {formatUptime(fst.startedAt)}</span>{/if}
            </p>
            <p class="hl-hero-note">{featured.statusMessage && featured.status !== 'running' && featured.status !== 'stopped' ? said(featured.statusMessage) : ''}</p>
            {#if faddr}<div class="hl-hero-addr" title={faddr}><CopyValue value={faddr} label="Copy server address" /></div>{/if}
            <div class="hl-hero-actions">
              <Button variant="primary" icon="terminal" href={`/servers/${featured.id}`}>Open console</Button>
              {#if canPowerServer(featured)}
                {@render toggle(featured, 'md')}
                <Button aria-keyshortcuts="R" title="Restart (R)" icon="refresh" loading={pending[featured.id] === 'restart'} disabled={featured.status !== 'running' && featured.status !== 'degraded'} onclick={() => void power(featured, 'restart')}>Restart</Button>
              {/if}
            </div>
          </div>
          <div class="hl-hero-stats">
            {@render bar('CPU', fv.cpuPct ?? 0, 100, fv.cpuPct !== null ? `${fv.cpuPct} %` : '–')}
            {@render bar('Memory', fv.memoryMi ?? 0, fv.memoryLimitMi || 1, fv.memoryMi !== null ? pair(fv.memoryMi, fv.memoryLimitMi) : '–')}
            <div class="sv-res"><div class="sv-res-head"><span>Disk</span><span class="sv-res-num">{featured.storageSizeGi} GiB volume</span></div></div>
          </div>
        {/key}
      </section>

      {#if clusterNodes.length}
        <aside class="hl-nodes" aria-label="Cluster">
          <div class="hl-nodes-head">
            <h2>Cluster</h2>
            <a href="/nodes">Nodes</a>
          </div>
          <table>
            <thead><tr><th>Node</th><th>CPU</th><th>Memory</th></tr></thead>
            <tbody>
              {#each clusterNodes as n (n.name)}
                {@const l = nodeLoad(n)}
                <tr class:is-down={!n.ready}>
                  <th scope="row">{n.name}</th>
                  {#if !n.ready}
                    <td colspan="2" class="hl-node-off">Not ready</td>
                  {:else if l.known}
                    <td title="CPU reserved: {l.cpuText}"><span class="hl-pct" class:is-hot={l.cpuPct >= 90}>{Math.round(l.cpuPct)}%</span><CapacityBar compact total={100} reserved={l.cpuPct} label={l.cpuText} /></td>
                    <td title="Memory reserved: {l.memText}"><span class="hl-pct" class:is-hot={l.memPct >= 90}>{Math.round(l.memPct)}%</span><CapacityBar compact total={100} reserved={l.memPct} label={l.memText} /></td>
                  {:else}
                    <td colspan="2" class="hl-node-off">No figures</td>
                  {/if}
                </tr>
              {/each}
            </tbody>
          </table>
          {#if roomiest}
            <p class="hl-nodes-fit">A new server can have up to <strong>{coresOf(roomiest.cpu)}</strong> and <strong>{bytesOf(roomiest.mem)}</strong>.</p>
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
          <li class="hl-card" data-key-scope data-s={srv.status}>
            <a class="hl-cover" href={`/servers/${srv.id}`} aria-label={`Open ${srv.name}`}>
              <GameArt name={g.name} scene={g.scene} art={g.art} steam={g.steam} seed={srv.id} dim={srv.status === 'stopped'} />
            </a>
            <div class="hl-card-body">
              <div class="hl-card-title">
                <a href={`/servers/${srv.id}`}><strong>{srv.name}</strong></a>
                <span><span class="hl-state" data-s={srv.status}>{words[srv.status] ?? srv.status}</span> · {g.name} · {srv.activeNode || srv.preferredNode || 'any node'}</span>
              </div>
              <div class="hl-card-actions">
                {#if canPowerServer(srv) && (srv.status === 'running' || srv.status === 'degraded')}
                  <Button aria-keyshortcuts="R" size="sm" variant="ghost" icon="refresh" label="Restart (R)" disabled={!!pending[srv.id]} onclick={() => void power(srv, 'restart')} />
                {/if}
                {#if canPowerServer(srv)}{@render toggle(srv, 'sm')}{/if}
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
              {:else}
                <span class="hl-mini">{srv.status === 'stopped' ? 'Not running' : 'Waiting for numbers…'}</span>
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
          <li class="sv-row" data-key-scope data-status={srv.status}>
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
                <span class="u-muted sv-off">{srv.status === 'stopped' ? 'Not running' : said(srv.statusMessage) || srv.clusterWarning || 'Waiting for numbers…'}</span>
              {/if}
            </div>
            <div class="sv-state">
              <Status tone={statusTone(srv.status)} busy={isTransitioning(srv.status)}>{words[srv.status] ?? srv.status}</Status>
            </div>
            <div class="sv-actions">
              {#if canPowerServer(srv) && (srv.status === 'running' || srv.status === 'degraded')}
                <Button aria-keyshortcuts="R" size="sm" variant="ghost" icon="refresh" label="Restart (R)" disabled={!!pending[srv.id]} onclick={() => void power(srv, 'restart')} />
              {/if}
              {#if canPowerServer(srv)}
                <Button size="sm" variant="ghost" icon="refresh" aria-keyshortcuts="R" title="Restart (R)" loading={pending[srv.id] === 'restart'} disabled={srv.status !== 'running' && srv.status !== 'degraded'} onclick={() => void power(srv, 'restart')}>Restart</Button>
                {@render toggle(srv, 'sm')}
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
  .hl-hero-bar { grid-column: 1 / -1; grid-row: 1; display: flex; align-items: center; justify-content: space-between; gap: 10px; min-width: 0; align-self: start; }
  .hl-switcher { background: rgb(10 12 16 / 0.34); backdrop-filter: blur(12px); box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.14); border-radius: 10px; padding: 3px; display: flex; align-items: center; gap: 2px; min-width: 0; max-width: 100%; overflow-x: auto; scrollbar-width: none; }
  .hl-switcher::-webkit-scrollbar { display: none; }
  .hl-sw-item { display: inline-flex; align-items: center; gap: 7px; flex: none; height: 28px; padding: 0 10px; border: 0; border-radius: 7px; background: transparent; color: rgb(255 255 255 / 0.74); font: inherit; font-size: 12.5px; font-weight: 500; cursor: pointer; transition: background-color 140ms ease, color 140ms ease; }
  .hl-sw-item:hover { background: rgb(255 255 255 / 0.12); color: #fff; }
  .hl-sw-item.is-active { background: rgb(255 255 255 / 0.22); color: #fff; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.24); }
  .hl-sw-item:focus-visible, .hl-sw-play:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .hl-sw-name { max-width: 160px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .hl-sw-dot { width: 6px; height: 6px; border-radius: 50%; flex: none; background: color-mix(in srgb, var(--success) 82%, white); }
  .hl-sw-dot[data-s='stopped'] { background: rgb(255 255 255 / 0.45); }
  .hl-sw-dot[data-s='degraded'], .hl-sw-dot[data-s='starting'], .hl-sw-dot[data-s='stopping'] { background: color-mix(in srgb, var(--warning) 82%, white); }
  .hl-sw-dot[data-s='failed'] { background: color-mix(in srgb, var(--danger) 82%, white); }
  .hl-sw-play { display: grid; place-items: center; flex: none; width: 34px; height: 34px; padding: 0; border: 0; border-radius: 10px; background: rgb(10 12 16 / 0.34); backdrop-filter: blur(12px); box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.14); color: rgb(255 255 255 / 0.8); cursor: pointer; transition: background-color 140ms ease, color 140ms ease; }
  .hl-sw-play:hover { background: rgb(10 12 16 / 0.56); color: #fff; }
  @media (prefers-reduced-motion: reduce) { .hl-sw-play { display: none; } }
  .hl-hero .hl-hero-actions { flex-wrap: wrap; }
  .sv-body { padding: 0 var(--space-6) var(--space-8); display: flex; flex-direction: column; gap: var(--space-4); }

  /* Featured server */
  .hl-hero { position: relative; display: grid; grid-template-columns: minmax(0, 1fr) 300px; grid-template-rows: auto 1fr; align-items: end; row-gap: 24px; column-gap: var(--space-6); min-height: 300px; margin: var(--space-6) var(--space-6) 0; padding: 24px 32px 32px; border-radius: 18px; overflow: hidden; color: white; isolation: isolate; box-shadow: 0 0 0 1px var(--line-strong); }
  .hl-hero-art { position: absolute; inset: 0; z-index: -2; }
  .hl-hero::before { content: ''; position: absolute; inset: 0; z-index: -1; background: linear-gradient(180deg, rgb(0 0 0 / 0.36), transparent 34%), linear-gradient(90deg, rgb(0 0 0 / 0.78), rgb(0 0 0 / 0.3) 62%, rgb(0 0 0 / 0.52)), linear-gradient(0deg, rgb(0 0 0 / 0.68), transparent 58%); }
  .hl-hero h1 { margin: 0; font-size: 44px; font-weight: 650; line-height: 1.05; letter-spacing: -0.03em; overflow-wrap: anywhere; }
  .hl-hero-facts { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 16px; margin: 8px 0 0; font-size: 14px; color: rgb(255 255 255 / 0.8); }
  .hl-hero-addr { display: flex; align-items: center; margin-top: 14px; max-width: 100%; min-width: 0; }
  .hl-hero-addr :global(.u-copy) { height: 32px; max-width: min(100%, 420px); min-width: 0; padding: 0 4px 0 11px; border-radius: 8px; background: rgb(10 12 16 / 0.64); backdrop-filter: blur(12px); color: #fff; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.28), 0 2px 10px rgb(0 0 0 / 0.28); transition: background-color 140ms ease, box-shadow 140ms ease; }
  .hl-hero-addr :global(.u-copy:hover) { background: rgb(10 12 16 / 0.82); box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.44), 0 2px 10px rgb(0 0 0 / 0.35); }
  .hl-hero-addr :global(.u-copy-value) { line-height: 32px; font-weight: 500; }
  .hl-hero-addr :global(.u-copy-btn) { color: rgb(255 255 255 / 0.88); }
  .hl-hero-addr :global(.u-copy-btn:hover) { background: rgb(255 255 255 / 0.16); color: #fff; }
  .hl-hero-actions { display: flex; gap: 8px; margin-top: 20px; }
  .hl-hero-actions :global(.u-btn:not(.u-btn-primary)) { background: rgb(10 12 16 / 0.64); backdrop-filter: blur(12px); color: #fff; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.28), 0 2px 10px rgb(0 0 0 / 0.25); }
  .hl-hero-actions :global(.u-btn:not(.u-btn-primary):hover:not(:disabled)) { background: rgb(10 12 16 / 0.82); box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.44), 0 2px 10px rgb(0 0 0 / 0.35); }
  /* Load straight on the picture, like the name: no box of its own. */
  .hl-hero-stats { display: flex; flex-direction: column; gap: 14px; text-shadow: 0 1px 8px rgb(0 0 0 / 0.6); }
  .hl-hero-stats .sv-res-head { font-size: 13px; }
  .hl-hero-stats .sv-res-head, .hl-hero-stats .sv-res-num { color: rgb(255 255 255 / 0.85); }
  .hl-hero-stats :global(.u-progress-head), .hl-hero-stats :global(.u-progress-meta) { color: white; }
  .sv-stats :global(.u-progress-head), .sv-stats :global(.u-progress-meta) { color: var(--ink); }
  .hl-hero-stats :global(.u-progress-track) { background: rgb(255 255 255 / 0.22); }




  /* Banner and cluster side by side */
  .hl-top { display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--space-4); margin: var(--space-6) var(--space-6) 0; }
  .hl-top.has-nodes { grid-template-columns: minmax(0, 1fr) 300px; }
  .hl-top .hl-hero { margin: 0; }
  .hl-hero-art { overflow: hidden; }
  .hl-hero-art :global(.ga) { width: 100%; height: 100%; }
  .hl-hero-body, .hl-hero-stats { grid-row: 2; }
  .hl-hero-body { grid-column: 1; min-width: 0; }
  .hl-hero-stats { grid-column: 2; }

  /* Cluster: one small table, percentages first, thin neutral bars under them. */
  .hl-nodes { display: flex; flex-direction: column; gap: 14px; padding: 20px; border-radius: 18px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); min-width: 0; }
  .hl-nodes-head { display: flex; align-items: baseline; justify-content: space-between; }
  .hl-nodes-head h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .hl-nodes-head a { font-size: 13px; color: var(--ink); text-decoration: none; }
  .hl-nodes-head a:hover { color: var(--ink); }
  .hl-nodes table { width: 100%; border-collapse: collapse; table-layout: fixed; font-size: 13px; }
  .hl-nodes thead th { padding: 0 0 8px; font-weight: 400; color: var(--ink); text-align: left; }
  .hl-nodes thead th:first-child { width: 46%; }
  .hl-nodes tbody th { padding: 9px 8px 9px 0; font-weight: 500; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; border-top: 1px solid var(--line); }
  .hl-nodes td { padding: 9px 10px 9px 0; border-top: 1px solid var(--line); vertical-align: middle; }
  .hl-nodes td:last-child { padding-right: 0; }
  .hl-pct { display: block; font-variant-numeric: tabular-nums; }
  .hl-pct.is-hot { color: var(--warning); }
  .hl-nodes tr.is-down th { color: var(--ink); }
  .hl-node-off { color: var(--ink); }
  .hl-nodes-fit { margin: auto 0 0; font-size: 13px; color: var(--ink-muted); }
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
  .hl-hero-note { margin: 8px 0 0; min-height: 18px; font-size: 13px; line-height: 18px; color: rgb(255 255 255 / 0.85); }
  .hl-toggle { display: inline-flex; min-width: 92px; }
  .hl-toggle.is-sm { min-width: 74px; }
  .hl-toggle :global(.u-btn) { width: 100%; justify-content: center; }
  .hl-mini { min-height: 18px; line-height: 18px; }
  .hl-note { overflow: hidden; text-overflow: ellipsis; max-width: 100%; }
  .hl-head-right { display: flex; align-items: center; gap: var(--space-3); margin-left: auto; }

  .hl-grid { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: var(--space-4); }
  /* Hover only sharpens the edge: nothing lifts or zooms. */
  .hl-card { display: flex; flex-direction: column; border-radius: 14px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); overflow: hidden; transition: box-shadow 140ms ease; }
  .hl-card:hover { box-shadow: inset 0 0 0 1px var(--ink-subtle); }
  .hl-cover { position: relative; display: block; aspect-ratio: 16 / 9; overflow: hidden; }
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
    .hl-hero { grid-template-columns: 1fr; grid-template-rows: auto auto auto; min-height: 300px; padding: 20px 24px 24px; }
    .hl-hero-body, .hl-hero-stats { grid-column: 1; grid-row: auto; }
  }
  /* One grid for the whole list: every row uses the same fixed columns, so addresses, numbers,
     states and buttons line up from row to row. */
  .sv-list { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(200px, 1fr) 210px minmax(200px, 280px) 110px 216px; border: 1px solid var(--line-strong); border-radius: var(--radius-lg); background: var(--bg-100); overflow: hidden; }
  .sv-row {
    position: relative;
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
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
  .sv-off { grid-column: 1 / -1; font-size: 13px; line-height: 34px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sv-stats { min-height: 34px; align-items: center; }
  .sv-res { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .sv-res-num { font-family: var(--font-figure); font-variant-numeric: tabular-nums; color: var(--ink); }
  .sv-res-head { display: flex; justify-content: space-between; gap: var(--space-2); font-size: 12px; color: var(--ink); white-space: nowrap; }
  .sv-state { display: flex; flex-direction: column; gap: 2px; }
  .sv-actions { display: flex; gap: var(--space-1); justify-content: flex-end; }
  .sv-addr { justify-self: start; min-width: 0; max-width: 100%; }
  .sv-addr :global(.u-copy) { max-width: 100%; }
  @media (max-width: 1100px) {
    .sv-list { grid-template-columns: 1fr auto; }
    .sv-row { grid-template-columns: 1fr auto; }
    .sv-addr, .sv-stats { grid-column: 1 / -1; }
    .sv-state { grid-row: 1; grid-column: 2; }
    .sv-actions { grid-column: 1 / -1; justify-content: flex-start; }
  }
</style>
