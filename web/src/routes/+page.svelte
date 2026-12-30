<script lang="ts">
  import ServerIcon from '$lib/components/ServerIcon.svelte';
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
    ErrorState,
    ListSkeleton,
    PageHeader,
    PageGround,
    PageLayout,
    Status,
    applyFilters,
    errorMessage,
    pushToast,
    type ActiveFilter,
    type MenuItem,
    Segmented,
    Skeleton, Reveal
  } from '@aelytud/kronos-ui';
  import Contingent from '$lib/components/Contingent.svelte';
  import GameArt from '$lib/components/GameArt.svelte';
  import { quotaOf } from '$lib/quota.js';
  import { BLOCKER_TEXT, parseScheduling } from '$lib/scheduling.js';
  import { gameOf } from '$lib/games.js';
  import { api } from '$lib/api/client.js';
  import { hasAnyPerm, hasPerm, isAccessLoaded, refreshNodes, syncServerAlerts } from '$lib/state/session.svelte.js';
  import {
    STATUS_WORD,
    formatMi,
    formatUptime,
    gameVersion,
    playersText,
    isTransitioning,
    statsView,
    primaryAddress,
    statusTone,
    bytesOf,
    coresOf,
    parseCpuMillicores,
    parseMemoryBytes,
    type ClusterNode,
    type MyQuotasResponse,
    type Server,
    type ServerStats
  } from '$lib/types/halcyon.js';

  type Power = 'start' | 'stop' | 'restart' | 'kill';

  let servers = $state<Server[]>([]);
  let stats = $state<Record<string, ServerStats>>({});
  let loading = $state(true);
  /** The list came through at least once; before that an empty list means nothing. */
  let arrived = $state(false);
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
      error = null;
      arrived = true;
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

  // --- What the person may still use ---------------------------------------------------------
  let mine = $state<MyQuotasResponse | null>(null);
  const contingent = $derived(quotaOf(mine, 'user', mine?.user.principalId));
  /** Changes with every start, stop, new and deleted server, so the figures follow at once. */
  const used = $derived(servers.map((s) => `${s.id}${s.status}`).join());
  $effect(() => {
    if (!arrived) return;
    void used;
    void api.get<MyQuotasResponse>('/quotas/me').then((q) => (mine = q)).catch(() => {});
  });

  const nodes = $derived([...new Set(servers.map((s) => s.activeNode || s.preferredNode).filter((n): n is string => Boolean(n)))]);
  const templates = $derived([...new Set(servers.map((s) => s.templateSlug))]);
  const fields = $derived([
    { key: 'status', label: 'Status', options: ['running', 'starting', 'stopping', 'stopped', 'degraded', 'failed'].map((v) => ({ value: v, label: STATUS_WORD[v] ?? v })) },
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

  /** Power actions in flight: the button shows it at once, the status follows optimistically. */
  let pending = $state<Record<string, Power>>({});
  const VERB: Record<Power, string> = { start: 'Starting', stop: 'Stopping', restart: 'Restarting', kill: 'Killing' };

  async function power(srv: Server, action: Power): Promise<void> {
    killTarget = null;
    if (pending[srv.id]) return;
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
    } finally {
      nodesTried = true;
    }
  }
  let nodesTried = $state(false);
  const mayNodes = $derived(isAccessLoaded() && hasAnyPerm('server.view', 'server.create', 'node.select'));
  // The cluster card keeps its place while it loads, so the banner beside it does not change size.
  const showNodes = $derived(mayNodes && (!nodesTried || clusterNodes.length > 0));
  $effect(() => {
    if (mayNodes) return pollVisible(loadNodes, 20_000);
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
      { label: 'Name and picture', onSelect: () => void goto(`/servers/${srv.id}?tab=settings`) },
      { label: 'Other picture on this device', onSelect: () => chooseBanner(srv.id) },
      { label: 'Usual picture on this device', disabled: !readPreference(bannerKey(srv.id)), onSelect: () => {
        try { localStorage.removeItem(bannerKey(srv.id)); }
        catch (err) {
          pushToast({ title: 'Could not reset banner', description: errorMessage(err), tone: 'danger' });
          return;
        }
        delete banners[srv.id];
      } },
      { label: 'Startup', onSelect: () => void goto(`/servers/${srv.id}?tab=startup`) },
      { separator: true },
      { label: 'Start', disabled: !allowPower || active, onSelect: () => void power(srv, 'start') },
      { label: 'Restart', disabled: !allowPower || !active || stopping, onSelect: () => void power(srv, 'restart') },
      { label: 'Stop', disabled: !allowPower || !active || stopping, onSelect: () => void power(srv, 'stop') },
      { label: 'Kill', danger: true, disabled: !allowPower || !active, onSelect: () => (killTarget = srv) }
    ];
  }

  // --- Landing: one featured server, the rest as covers; the dense list is one click away ----
  function readPreference(key: string) {
    try { return localStorage.getItem(key); } catch { return null; }
  }

  const VIEW_KEY = 'halcyon:view';
  let view = $state<'cards' | 'list'>(readPreference(VIEW_KEY) === 'list' ? 'list' : 'cards');
  function setView(v: string): void {
    view = v === 'list' ? 'list' : 'cards';
    try { localStorage.setItem(VIEW_KEY, view); } catch { /* Keep the selection in memory. */ }
  }
  /** Live use as a share of the server's limits; null parts while it is not running. */
  const sv = (s: Server) => statsView(s, stats[s.id] ?? null);
  let featuredId = $state<string | null>(null);
  const rotation = $derived.by(() => {
    const online = servers.filter(s => s.status === 'running');
    return (online.length ? online : servers.slice()).sort((a, b) => a.name.localeCompare(b.name));
  });
  const featured = $derived(rotation.find(s => s.id === featuredId) ?? rotation[0] ?? null);
  const currentId = $derived(featured?.id);
  const canRotate = $derived(rotation.length > 1);
  $effect(() => { featuredId = currentId ?? null; });
  let focused = $state(false);
  $effect(() => {
    const id = currentId;
    if (!id || loading || focused || !canRotate) return;
    // Depend on the id so polling the same servers doesn't restart the countdown.
    const timer = window.setTimeout(() => {
      const index = rotation.findIndex(s => s.id === id);
      featuredId = rotation[(index + 1) % rotation.length]?.id ?? null;
    }, 20_000);
    return () => window.clearTimeout(timer);
  });

  const bannerKey = (id: string) => 'halcyon:banner:' + id;
  let banners = $state<Record<string, string>>({});
  function artwork(s: Server) {
    return banners[s.id] || (s.bannerRevision ? '/api/v1/servers/' + s.id + '/banner?v=' + s.bannerRevision : undefined);
  }
  const serverIds = $derived(JSON.stringify(servers.map(s => s.id).sort()));
  $effect(() => {
    const saved: Record<string, string> = {};
    for (const id of JSON.parse(serverIds) as string[]) {
      const image = readPreference(bannerKey(id));
      if (image) saved[id] = image;
    }
    banners = saved;
  });

  function chooseBanner(id: string) {
    const picker = document.createElement('input');
    picker.type = 'file';
    picker.accept = 'image/png,image/jpeg,image/webp';
    picker.onchange = async () => {
      const file = picker.files?.[0];
      if (!file) return;
      try {
        const image = await createImageBitmap(file);
        const canvas = document.createElement('canvas');
        const scale = Math.min(1, 1920 / image.width, 1080 / image.height);
        canvas.width = Math.max(1, Math.round(image.width * scale));
        canvas.height = Math.max(1, Math.round(image.height * scale));
        canvas.getContext('2d')!.drawImage(image, 0, 0, canvas.width, canvas.height);
        image.close();
        const data = canvas.toDataURL('image/webp', 0.85);
        localStorage.setItem(bannerKey(id), data);
        banners[id] = data;
      } catch (err) {
        pushToast({ title: 'Could not save banner in this browser', description: errorMessage(err), tone: 'danger' });
      }
    };
    picker.click();
  }
  /** A short list needs no search; one that is on stays visible, so nothing is hidden silently. */
  const showFilters = $derived(view === 'list' || servers.length > 6 || filters.length > 0 || search !== '');

  /** By name only: a card never moves because it was started or got busier. */
  const sorted = $derived(filtered.slice().sort((a, b) => a.name.localeCompare(b.name)));
  /** Status text for people: the scheduler's verdict becomes one plain sentence. */
  function said(msg: string | null | undefined): string {
    const p = parseScheduling(msg);
    return p ? `Can't start: ${BLOCKER_TEXT[p.blockers[0]!].replace(/\.$/, '').replace(/^\w/, (c) => c.toLowerCase())}.` : (msg ?? '');
  }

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
      <Button {size} icon="play" data-act="start" loading={pending[srv.id] === 'start'} onclick={() => void power(srv, 'start')}>Start</Button>
    {:else}
      <Button {size} variant={size === 'sm' ? 'ghost' : undefined} icon="stop" data-act="stop" loading={pending[srv.id] === 'stop'} disabled={srv.status === 'stopping'} onclick={() => void power(srv, 'stop')}>Stop</Button>
    {/if}
  </span>
{/snippet}

{#snippet bar(label: string, used: number, limit: number, text: string)}
  <Progress {label} value={pct(used, limit)} meta={text} live />
{/snippet}

<PageGround variant="stars" strength={0.4}>
<PageLayout>
  {#snippet header()}
    <PageHeader
      breadcrumbs={[{ label: 'Game servers' }]}
      title="Servers"
      description="Create, start, and monitor game servers on the cluster."
    >
      {#snippet actions()}
        <Segmented items={[{ value: 'cards', label: 'Covers' }, { value: 'list', label: 'List' }]} value={view} onchange={setView} />
        {#if canCreate && (loading || servers.length)}<Button variant="primary" icon="plus" shortcut="g n" href="/servers/new">Create server</Button>{/if}
      {/snippet}
    </PageHeader>
  {/snippet}

  {#if loading}
    <div class="hl-top" class:has-nodes={showNodes} aria-busy="true">
      <div class="hl-skel is-hero"><Skeleton shape="block" height="100%" /></div>
      {#if showNodes}<div class="hl-skel is-hero"><Skeleton shape="block" height="100%" /></div>{/if}
    </div>
  {:else if featured}
    <div class="hl-top" class:has-nodes={showNodes}>
      <section class="hl-hero" aria-label={featured.name} data-key-scope
        onfocusin={(event) => focused = event.target instanceof Element && event.target.matches(':focus-visible')} onfocusout={() => focused = false}>
        <!-- The whole banner opens the server; the address and the buttons lie on top of it. -->
        <a class="hl-hero-link" href={`/servers/${featured.id}`} aria-label="Open {featured.name}"></a>
        {#key featured.id}
          {@const fg = gameOf(featured.templateSlug)}
          <div class="hl-hero-art" in:fade={{ duration: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 300 }}>
            {#if artwork(featured)}
              <img class="ga" src={artwork(featured)} alt="" />
            {:else}
              <GameArt name={fg.name} scene={fg.scene} art={fg.art} steam={fg.steam} seed={featured.id} dim={featured.status === 'stopped'} large />
            {/if}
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
              <span class="hl-state" data-s={featured.status}>{STATUS_WORD[featured.status] ?? featured.status}</span>
              <span>{[fg.name, gameVersion(featured, fst)].filter(Boolean).join(' ')}</span>
              {#if playersText(fst)}<span title={fst?.game?.online.join(', ')}>{playersText(fst)}</span>{/if}
              {#if featured.activeNode}<span>on {featured.activeNode}</span>{/if}
              {#if fst?.startedAt}<span>up {formatUptime(fst.startedAt)}</span>{/if}
            </p>
            <p class="hl-hero-note">{featured.statusMessage && featured.status !== 'running' && featured.status !== 'stopped' ? said(featured.statusMessage) : ''}</p>
            {#if faddr}<div class="hl-hero-addr" title={faddr}><CopyValue value={faddr} label="Copy server address" /></div>{/if}
            <div class="hl-hero-actions on-picture">
              <Button variant="primary" icon="terminal" href={`/servers/${featured.id}`}>Open console</Button>
              {#if canPowerServer(featured)}
                {@render toggle(featured, 'md')}
                <Button aria-keyshortcuts="R" title="Restart (R)" icon="refresh" data-act="restart" loading={pending[featured.id] === 'restart'} disabled={featured.status !== 'running' && featured.status !== 'degraded'} onclick={() => void power(featured, 'restart')}>Restart</Button>
              {/if}
            </div>
          </div>
          <div class="hl-hero-stats">
            {@render bar('CPU', fv.cpuPct ?? 0, 100, fv.cpuPct !== null ? `${fv.cpuPct} %` : '')}
            {@render bar('Memory', fv.memoryMi ?? 0, fv.memoryLimitMi || 1, fv.memoryMi !== null ? pair(fv.memoryMi, fv.memoryLimitMi) : '')}
            <div class="sv-res"><div class="sv-res-head"><span>Disk</span><span class="sv-res-num">{featured.storageSizeGi} GiB volume</span></div></div>
          </div>
        {/key}
      </section>

      {#if showNodes && !clusterNodes.length}
        <div class="hl-skel is-hero" aria-busy="true"><Skeleton shape="block" height="100%" /></div>
      {:else if clusterNodes.length}
        <aside class="hl-nodes" aria-label="Cluster">
          <div class="hl-nodes-head">
            <h2>Cluster</h2>
            <a href="/nodes">Nodes</a>
          </div>
          <div class="hl-node-grid" role="list">
            <div class="hl-node-head" aria-hidden="true">
              <span>Node</span>
              <span>CPU</span>
              <span>Memory</span>
            </div>
            {#each clusterNodes as n (n.name)}
              {@const l = nodeLoad(n)}
              <div class="hl-node-row" class:is-down={!n.ready} role="listitem">
                <span class="hl-node-name">{n.name}</span>
                {#if !n.ready}
                  <span class="hl-node-off">Not ready</span>
                {:else if l.known}
                  <div class="hl-node-metric" title="CPU reserved: {l.cpuText}">
                    <span class="hl-pct" class:is-hot={l.cpuPct >= 90}>{Math.round(l.cpuPct)}%</span>
                    <CapacityBar compact total={100} reserved={l.cpuPct} label={l.cpuText} />
                  </div>
                  <div class="hl-node-metric" title="Memory reserved: {l.memText}">
                    <span class="hl-pct" class:is-hot={l.memPct >= 90}>{Math.round(l.memPct)}%</span>
                    <CapacityBar compact total={100} reserved={l.memPct} label={l.memText} />
                  </div>
                {:else}
                  <span class="hl-node-off">No figures</span>
                {/if}
              </div>
            {/each}
          </div>
          {#if roomiest}
            <p class="hl-nodes-fit">A new server can have up to <strong>{coresOf(roomiest.cpu)}</strong> and <strong>{bytesOf(roomiest.mem)}</strong>.</p>
          {/if}
        </aside>
      {/if}
    </div>
  {/if}

  <div class="sv-body">
    {#if contingent}<Contingent quota={contingent} />{/if}
    {#if showFilters && arrived}
      <FilterBar {fields} bind:filters bind:search searchPlaceholder="Search name, template or owner" summary={`${filtered.length} of ${servers.length}`} />
    {/if}

    <Reveal when={error && arrived}>
      <Callout tone="danger" word="No connection">{error} This is the last known state; Halcyon keeps trying.</Callout>
    </Reveal>

    {#if loading && view === 'list'}
      <ListSkeleton rows={4} />
    {:else if loading}
      <div class="hl-grid" aria-busy="true">{#each [1, 2, 3] as i (i)}<div class="hl-skel is-card"><Skeleton shape="block" height="100%" /></div>{/each}</div>
    {:else if !arrived}
      <ErrorState title="The servers could not be loaded" description={error ?? undefined} onretry={() => void loadServers()} />
    {:else if filtered.length === 0}
      <EmptyState
        title={servers.length ? 'No server matches' : 'No servers yet'}
        description={servers.length ? 'Change the search or remove a filter.' : canCreate ? 'Pick a game, choose a size, and Halcyon sets it up.' : 'Servers that somebody shares with you show up here.'}
      >
        {#snippet action()}
          {#if servers.length}
            <Button onclick={() => ((search = ''), (filters = []))}>Show all servers</Button>
          {:else if canCreate}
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
              {#if artwork(srv)}
                <img class="ga" src={artwork(srv)} alt="" />
              {:else}
                <GameArt name={g.name} scene={g.scene} art={g.art} steam={g.steam} seed={srv.id} dim={srv.status === 'stopped'} />
              {/if}
            </a>
            <div class="hl-card-body">
              <div class="hl-card-title">
                <a href={`/servers/${srv.id}`}><strong>{srv.name}</strong></a>
                <span><span class="hl-state" data-s={srv.status}>{STATUS_WORD[srv.status] ?? srv.status}</span> · {[g.name, gameVersion(srv, stats[srv.id])].filter(Boolean).join(' ')} · {srv.activeNode || srv.preferredNode || 'any node'}</span>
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
                <span class="hl-mini" title={stats[srv.id]?.game?.online.join(', ')}>{playersText(stats[srv.id]) ? `${playersText(stats[srv.id])} · ` : ''}{v.cpuPct} % CPU · {pair(v.memoryMi, v.memoryLimitMi)}</span>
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
          <li class="sv-row" data-key-scope data-status={srv.status}>
            <a class="sv-main" href={`/servers/${srv.id}`}>
              <span class="sv-glyph"><ServerIcon server={srv} /></span>
              <span class="sv-title">
                <strong>{srv.name}</strong>
                <span class="u-muted">{[gameOf(srv.templateSlug).name, gameVersion(srv, stats[srv.id])].filter(Boolean).join(' ')} · {srv.activeNode || srv.preferredNode || 'auto'}{srv.ownerName ? ` · ${srv.ownerName}` : ''}</span>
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
              <Status tone={statusTone(srv.status)} busy={isTransitioning(srv.status)}>{STATUS_WORD[srv.status] ?? srv.status}</Status>
              {#if playersText(stats[srv.id])}<span class="u-muted sv-players" title={stats[srv.id]?.game?.online.join(', ')}>{playersText(stats[srv.id])}</span>{/if}
            </div>
            <div class="sv-actions">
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
</PageLayout>
</PageGround>

<style>
  .hl-cover img, .hl-hero-art img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .hl-hero .hl-hero-actions { flex-wrap: wrap; }
  .sv-body { display: flex; flex-direction: column; gap: var(--space-4); }

  /* Featured server */
  .hl-hero { position: relative; display: grid; grid-template-columns: minmax(0, 1fr) 300px; grid-template-rows: 1fr; align-items: end; row-gap: var(--space-6); column-gap: var(--space-6); min-height: 300px; padding: var(--space-6) var(--space-8) var(--space-8); border-radius: 18px; overflow: hidden; color: white; isolation: isolate; background: black; }
  /* One pixel inside: at the rounded edge the picture would shine through the shade above it. */
  .hl-hero-art { position: absolute; inset: 1px; z-index: -2; border-radius: 17px; }
  .hl-hero::before { content: ''; position: absolute; inset: 0; z-index: -1; background: linear-gradient(180deg, rgb(0 0 0 / 0.36), transparent 34%), linear-gradient(90deg, rgb(0 0 0 / 0.78), rgb(0 0 0 / 0.3) 62%, rgb(0 0 0 / 0.52)), linear-gradient(0deg, rgb(0 0 0 / 0.68), transparent 58%); }
  .hl-hero h1 { margin: 0; font-size: 44px; font-weight: 650; line-height: 1.05; letter-spacing: -0.03em; overflow-wrap: anywhere; }
  .hl-hero-facts { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-1) var(--space-4); margin: var(--space-2) 0 0; font-size: 14px; color: rgb(255 255 255 / 0.8); }
  .hl-hero-addr { display: flex; align-items: center; margin-top: var(--space-3); max-width: 100%; min-width: 0; }
  .hl-hero-addr :global(.u-copy) { height: 32px; max-width: min(100%, 420px); min-width: 0; padding: 0 var(--space-1) 0 var(--space-3); border-radius: 8px; background: rgb(10 12 16 / 0.64); backdrop-filter: blur(12px); color: white; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.28), 0 2px 10px rgb(0 0 0 / 0.28); transition: background-color 140ms ease, box-shadow 140ms ease; }
  .hl-hero-addr :global(.u-copy:hover) { background: rgb(10 12 16 / 0.82); box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.44), 0 2px 10px rgb(0 0 0 / 0.35); }
  .hl-hero-addr :global(.u-copy-value) { line-height: 32px; font-weight: 500; }
  .hl-hero-addr :global(.u-copy-btn) { color: rgb(255 255 255 / 0.88); }
  .hl-hero-addr :global(.u-copy-btn:hover) { background: rgb(255 255 255 / 0.16); color: white; }
  .hl-hero-actions { display: flex; gap: var(--space-2); margin-top: var(--space-5); }
  /* Load straight on the picture, like the name: no box of its own. */
  .hl-hero-stats { display: flex; flex-direction: column; gap: var(--space-3); text-shadow: 0 1px 8px rgb(0 0 0 / 0.6); }
  .hl-hero-stats .sv-res-head { font-size: 13px; }
  .hl-hero-stats .sv-res-head, .hl-hero-stats .sv-res-num { color: rgb(255 255 255 / 0.85); }
  .hl-hero-stats :global(.u-progress-head), .hl-hero-stats :global(.u-progress-meta) { color: white; }
  .sv-stats :global(.u-progress-head), .sv-stats :global(.u-progress-meta) { color: var(--ink); }
  .hl-hero-stats :global(.u-progress-track) { background: rgb(255 255 255 / 0.22); }

  .hl-skel :global(.u-skel) { height: 100%; border-radius: 14px; }
  .hl-skel.is-hero { height: 300px; }
  .hl-skel.is-hero :global(.u-skel) { border-radius: 18px; }
  .hl-skel.is-card { aspect-ratio: 1 / 1; }

  /* Banner and cluster side by side */
  .hl-top { display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--space-4); }
  .hl-top.has-nodes { grid-template-columns: minmax(0, 1fr) 300px; }
  .hl-hero-link { position: absolute; inset: 0; z-index: 0; border-radius: inherit; }
  .hl-hero-link:focus-visible { outline: 2px solid var(--focus); outline-offset: -4px; }
  .hl-hero-body, .hl-hero-stats { position: relative; z-index: 1; pointer-events: none; }
  .hl-hero-addr, .hl-hero-actions { pointer-events: auto; }
  .hl-hero-actions { width: fit-content; }
  .hl-hero-addr { width: fit-content; }
  .hl-hero-art { overflow: hidden; }
  .hl-hero-art :global(.ga) { width: 100%; height: 100%; }
  .hl-hero-body, .hl-hero-stats { grid-row: 1; }
  .hl-hero-body { grid-column: 1; min-width: 0; }
  .hl-hero-stats { grid-column: 2; }

  /* Cluster card */
  .hl-nodes { display: flex; flex-direction: column; gap: var(--space-3); padding: var(--space-5); border-radius: 18px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); min-width: 0; }
  .hl-nodes-head { display: flex; align-items: baseline; justify-content: space-between; }
  .hl-nodes-head h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .hl-nodes-head a { font-size: 13px; color: var(--ink); text-decoration: none; }
  .hl-nodes-head a:hover { color: var(--ink); }
  .hl-node-grid { display: flex; flex-direction: column; font-size: 13px; }
  .hl-node-head,
  .hl-node-row { display: grid; grid-template-columns: minmax(0, 1.9fr) minmax(0, 1fr) minmax(0, 1fr); align-items: center; gap: var(--space-2); }
  .hl-node-head { padding-bottom: var(--space-2); color: var(--ink-muted); font-size: 12px; }
  .hl-node-row { padding: var(--space-2) 0; border-top: 1px solid var(--line); }
  .hl-node-name { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .hl-node-metric { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .hl-pct { display: block; font-variant-numeric: tabular-nums; }
  .hl-pct.is-hot { color: var(--warning); }
  .hl-node-row.is-down .hl-node-name { color: var(--ink-muted); }
  .hl-node-off { grid-column: span 2; color: var(--ink-muted); }
  .hl-nodes-fit { margin: auto 0 0; font-size: 13px; color: var(--ink-muted); }
  .hl-nodes-fit strong { color: var(--ink); font-variant-numeric: tabular-nums; font-weight: 600; }
  @media (max-width: 1100px) { .hl-top.has-nodes { grid-template-columns: minmax(0, 1fr); } }
  /* Status as a coloured word: no capsule, no dot. */
  .hl-state { font: inherit; color: var(--success); }
  .hl-card-title .hl-state[data-s='running'] { color: var(--success); }
  .hl-state[data-s='stopped'], .hl-state[data-s='unknown'] { color: var(--ink-muted); }
  .hl-state[data-s='degraded'], .hl-state[data-s='starting'], .hl-state[data-s='stopping'] { color: var(--warning); }
  .hl-state[data-s='failed'] { color: var(--danger); }
  .hl-hero .hl-state { font-weight: 600; color: color-mix(in srgb, var(--success) 35%, white); }
  .hl-hero .hl-state[data-s='stopped'], .hl-hero .hl-state[data-s='unknown'] { color: rgb(255 255 255 / 0.7); }
  .hl-hero .hl-state[data-s='degraded'], .hl-hero .hl-state[data-s='starting'], .hl-hero .hl-state[data-s='stopping'] { color: color-mix(in srgb, var(--warning) 55%, white); }
  .hl-hero .hl-state[data-s='failed'] { color: color-mix(in srgb, var(--danger) 50%, white); }
  .hl-hero-note { margin: var(--space-2) 0 0; min-height: 18px; font-size: 13px; line-height: 18px; color: rgb(255 255 255 / 0.85); }
  .hl-toggle { display: inline-flex; min-width: 92px; }
  .hl-toggle.is-sm { min-width: 74px; }
  .hl-toggle :global(.u-btn) { width: 100%; justify-content: center; }
  .hl-mini { min-height: 18px; line-height: 18px; }
  .hl-note { overflow: hidden; text-overflow: ellipsis; max-width: 100%; }

  .hl-grid { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(min(280px, 100%), 1fr)); gap: var(--space-4); }
  /* Hover only sharpens the edge: nothing lifts or zooms. */
  .hl-card { display: flex; flex-direction: column; border-radius: 14px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); overflow: hidden; transition: box-shadow 140ms ease; }
  .hl-card:hover { box-shadow: inset 0 0 0 1px var(--ink-subtle); }
  .hl-cover { position: relative; display: block; aspect-ratio: 16 / 9; overflow: hidden; }
  .hl-cover:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .hl-card-body { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--space-2); padding: var(--space-3) var(--space-3) var(--space-1) var(--space-3); }
  .hl-card-title { display: flex; flex-direction: column; min-width: 0; }
  .hl-card-title a { color: var(--ink); text-decoration: none; }
  .hl-card-title a:hover { text-decoration: underline; }
  .hl-card-title span { font-size: 12px; color: var(--ink-muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .hl-card-actions { display: flex; gap: 2px; flex: none; }
  /* Address on its own line (it may be a long hostname), the load under it. */
  .hl-card-foot { display: flex; flex-direction: column; align-items: flex-start; gap: var(--space-1); min-width: 0; padding: var(--space-1) var(--space-3) var(--space-3) var(--space-3); }
  .hl-card-foot :global(.u-copy) { max-width: 100%; }
  .hl-mini { font-size: 12px; color: var(--ink-muted); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .hl-card[data-s='stopped'] .hl-card-title strong { color: var(--ink-muted); }

  @media (max-width: 960px) {
    .hl-hero { grid-template-columns: 1fr; grid-template-rows: auto auto; min-height: 300px; padding: var(--space-5) var(--space-6) var(--space-6); }
    .hl-hero-body, .hl-hero-stats { grid-column: 1; grid-row: auto; }
  }
  /* One grid for the whole list: every row uses the same fixed columns, so addresses, numbers,
     states and buttons line up from row to row. */
  .sv-list { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(200px, 1fr) minmax(210px, max-content) minmax(200px, 320px) 110px 216px; position: relative; border-radius: var(--radius-md); background: var(--bg-100); overflow: hidden; }
  .sv-list::after { content: ''; position: absolute; inset: 0; z-index: 2; border-radius: inherit; box-shadow: inset 0 0 0 1px var(--line-strong); pointer-events: none; }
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
  .sv-res { display: flex; flex-direction: column; gap: var(--space-1); min-width: 0; }
  .sv-res-num { font-family: var(--font-figure); font-variant-numeric: tabular-nums; color: var(--ink); }
  .sv-res-head { display: flex; justify-content: space-between; gap: var(--space-2); font-size: 12px; color: var(--ink); white-space: nowrap; }
  .sv-state { display: flex; flex-direction: column; gap: 2px; }
  .sv-players { display: block; font-size: 12px; white-space: nowrap; }
  .sv-actions { display: flex; gap: var(--space-1); justify-content: flex-end; }
  .sv-addr { justify-self: end; min-width: 0; max-width: 440px; }
  .sv-addr :global(.u-copy) { max-width: 100%; }
  @media (max-width: 1100px) {
    .sv-list { grid-template-columns: 1fr auto; }
    .sv-row { grid-template-columns: 1fr auto; }
    .sv-addr, .sv-stats { grid-column: 1 / -1; }
    .sv-addr { justify-self: start; max-width: 100%; }
    .sv-state { grid-row: 1; grid-column: 2; }
    .sv-actions { grid-column: 1 / -1; justify-content: flex-start; }
  }
</style>
