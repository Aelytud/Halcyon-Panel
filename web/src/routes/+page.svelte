<script lang="ts">
  import { goto } from '$app/navigation';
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
  import { gameOf } from '$lib/games.js';
  import { api } from '$lib/api/client.js';
  import { session } from '$lib/state/session.svelte.js';
  import {
    formatMi,
    isTransitioning,
    primaryAddress,
    statusTone,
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

  const canCreate = $derived(session.can('server.create'));
  const canPower = $derived(session.can('server.power'));

  async function loadServers(): Promise<void> {
    error = null;
    try {
      servers = await api.get<Server[]>('/servers');
    } catch (err) {
      error = errorMessage(err);
    } finally {
      loading = false;
    }
  }

  async function loadStats(): Promise<void> {
    const live = servers.filter((s) => s.status !== 'stopped');
    const results = await Promise.allSettled(live.map((s) => api.get<ServerStats>(`/servers/${s.id}/stats`)));
    const next: Record<string, ServerStats> = {};
    results.forEach((r) => r.status === 'fulfilled' && (next[r.value.serverId] = r.value));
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
    { key: 'status', label: 'Status', options: ['running', 'starting', 'stopped', 'degraded', 'failed'].map((v) => ({ value: v, label: v })) },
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

  const online = $derived(servers.filter((s) => s.status === 'running').length);
  const problems = $derived(servers.filter((s) => s.status === 'failed' || s.status === 'degraded').length);

  async function power(srv: Server, action: Power): Promise<void> {
    try {
      const res = await api.post<Server>(`/servers/${srv.id}/power`, { action });
      servers = servers.map((s) => (s.id === srv.id ? res : s));
      pushToast({ title: `${srv.name}: ${action}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Power action failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      killTarget = null;
    }
  }

  function menuFor(srv: Server): MenuItem[] {
    const running = srv.status !== 'stopped';
    return [
      { label: 'Open console', onSelect: () => void goto(`/servers/${srv.id}`) },
      { label: 'Files', onSelect: () => void goto(`/servers/${srv.id}?tab=files`) },
      { label: 'Startup', onSelect: () => void goto(`/servers/${srv.id}?tab=startup`) },
      { separator: true },
      { label: 'Start', disabled: !canPower || running, onSelect: () => void power(srv, 'start') },
      { label: 'Restart', disabled: !canPower || !running, onSelect: () => void power(srv, 'restart') },
      { label: 'Stop', disabled: !canPower || !running, onSelect: () => void power(srv, 'stop') },
      { label: 'Kill', danger: true, disabled: !canPower || !running, onSelect: () => (killTarget = srv) }
    ];
  }

  // --- Landing: one featured server, the rest as covers; the dense list is one click away ----
  const VIEW_KEY = 'halcyon:view';
  let view = $state<'cards' | 'list'>(typeof localStorage !== 'undefined' && localStorage.getItem(VIEW_KEY) === 'list' ? 'list' : 'cards');
  function setView(v: string): void {
    view = v === 'list' ? 'list' : 'cards';
    localStorage.setItem(VIEW_KEY, view);
  }
  const players = (s: Server) => stats[s.id]?.players?.online ?? 0;
  const featured = $derived(
    servers
      .filter((s) => s.status === 'running' || s.status === 'degraded')
      .sort((a, b) => players(b) - players(a))[0] ?? servers[0] ?? null
  );
  const playersNow = $derived(Object.values(stats).reduce((n, st) => n + (st.players?.online ?? 0), 0));
  const troubled = $derived(servers.filter((s) => s.status === 'failed' || s.status === 'degraded'));
  const sorted = $derived(
    filtered.slice().sort((a, b) => Number(b.status !== 'stopped') - Number(a.status !== 'stopped') || players(b) - players(a) || a.name.localeCompare(b.name))
  );
  function uptime(sec: number): string {
    const d = Math.floor(sec / 86400);
    const h = Math.floor((sec % 86400) / 3600);
    const m = Math.floor((sec % 3600) / 60);
    return d ? `${d} d ${h} h` : h ? `${h} h ${m} min` : `${m} min`;
  }
  const words: Record<string, string> = { running: 'Online', starting: 'Starting', stopped: 'Asleep', degraded: 'Struggling', failed: 'Down', unknown: 'Unknown' };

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
    {@const fg = gameOf(featured.templateSlug)}
    {@const fst = stats[featured.id]}
    {@const faddr = primaryAddress(featured)}
    <section class="hl-hero" aria-label="Featured server">
      <div class="hl-hero-art"><GameArt scene={fg.scene} seed={featured.id} dim={featured.status === 'stopped'} /></div>
      <div class="hl-hero-body">
        <p class="hl-eyebrow">{fst?.players?.online ? 'Most played right now' : featured.status === 'stopped' ? 'Asleep' : 'Online now'} · {fg.name}</p>
        <h1>{featured.name}</h1>
        <div class="hl-hero-facts">
          {#if fst?.players}<span class="hl-big"><strong>{fst.players.online}</strong> / {fst.players.max} playing</span>{/if}
          <span class="hl-pill" data-s={featured.status}><span class="hl-dot"></span>{words[featured.status]}</span>
          {#if fst?.running}<span>up {uptime(fst.uptimeSec)}</span>{/if}
        </div>
        {#if faddr}<div class="hl-hero-addr"><span>Join at</span><CopyValue value={faddr} label="Copy address" /></div>{/if}
        <div class="hl-hero-actions">
          <Button variant="primary" icon="terminal" href={`/servers/${featured.id}`}>Open console</Button>
          {#if canPower}
            {#if featured.status === 'stopped'}
              <Button icon="play" onclick={() => void power(featured, 'start')}>Wake it up</Button>
            {:else}
              <Button variant="ghost" icon="refresh" onclick={() => void power(featured, 'restart')}>Restart</Button>
            {/if}
          {/if}
        </div>
      </div>
      {#if fst?.running}
        <div class="hl-hero-stats">
          {@render bar('CPU', fst.cpuPct, fst.cpuLimitPct, `${fst.cpuPct} %`)}
          {@render bar('Memory', fst.memoryMi, fst.memoryLimitMi, pair(fst.memoryMi, fst.memoryLimitMi))}
          {@render bar('Disk', fst.diskMi, fst.diskLimitMi, pair(fst.diskMi, fst.diskLimitMi))}
        </div>
      {/if}
    </section>

    <div class="hl-strip">
      <div><strong>{online}</strong><span>of {servers.length} online</span></div>
      <div><strong>{playersNow}</strong><span>{playersNow === 1 ? 'player' : 'players'} right now</span></div>
      <div><strong>{nodes.length}</strong><span>{nodes.length === 1 ? 'node' : 'nodes'} in use</span></div>
      <div class:is-bad={troubled.length > 0}><strong>{troubled.length}</strong><span>{troubled.length ? 'need you' : 'problems'}</span></div>
    </div>

    {#each troubled as t (t.id)}
      <a class="hl-trouble" href={`/servers/${t.id}`}>
        <span class="hl-dot is-bad"></span>
        <strong>{t.name}</strong>
        <span>{t.clusterWarning || (t.status === 'failed' ? 'Stopped working. Open the console to see why.' : 'Running, but not healthy.')}</span>
        <Icon name="chevron-right" size={14} />
      </a>
    {/each}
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
          {@const st = stats[srv.id]}
          {@const addr = primaryAddress(srv)}
          <li class="hl-card" data-s={srv.status}>
            <a class="hl-cover" href={`/servers/${srv.id}`} aria-label={`Open ${srv.name}`}>
              <GameArt scene={g.scene} seed={srv.id} dim={srv.status === 'stopped'} />
              <span class="hl-pill is-over" data-s={srv.status}><span class="hl-dot"></span>{words[srv.status]}</span>
              {#if st?.players}<span class="hl-players"><strong>{st.players.online}</strong>/{st.players.max}</span>{/if}
            </a>
            <div class="hl-card-body">
              <div class="hl-card-title">
                <a href={`/servers/${srv.id}`}><strong>{srv.name}</strong></a>
                <span>{g.name} · {srv.activeNode || srv.preferredNode || 'any node'}</span>
              </div>
              <div class="hl-card-actions">
                {#if canPower}
                  {#if srv.status === 'stopped'}
                    <Button size="sm" icon="play" onclick={() => void power(srv, 'start')}>Start</Button>
                  {:else}
                    <Button size="sm" variant="ghost" icon="stop" aria-label={`Stop ${srv.name}`} onclick={() => void power(srv, 'stop')} />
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
              {#if st?.running}<span class="hl-mini">{st.cpuPct} % CPU · {pair(st.memoryMi, st.memoryLimitMi)}</span>{/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else}
      <ul class="sv-list">
        {#each filtered as srv (srv.id)}
          {@const st = stats[srv.id]}
          {@const addr = primaryAddress(srv)}
          {@const logo = matchBrandIcon({ name: srv.templateSlug, slug: srv.templateSlug })}
          <li class="sv-row" data-status={srv.status}>
            <a class="sv-main" href={`/servers/${srv.id}`}>
              <span class="sv-glyph">{#if logo}<BrandMark icon={logo} size={18} />{:else}<GameArt scene={gameOf(srv.templateSlug).scene} seed={srv.id} />{/if}</span>
              <span class="sv-title">
                <strong>{srv.name}</strong>
                <span class="u-muted">{gameOf(srv.templateSlug).name} · {srv.activeNode || srv.preferredNode || 'auto'}{srv.ownerName ? ` · ${srv.ownerName}` : ''}</span>
              </span>
            </a>
            <div class="sv-addr">
              {#if addr}<CopyValue value={addr} />{:else}<span class="u-muted">No public address</span>{/if}
            </div>
            <div class="sv-stats">
              {#if st?.running}
                {@render bar('CPU', st.cpuPct, st.cpuLimitPct, `${st.cpuPct} %`)}
                {@render bar('Memory', st.memoryMi, st.memoryLimitMi, pair(st.memoryMi, st.memoryLimitMi))}
                {@render bar('Disk', st.diskMi, st.diskLimitMi, pair(st.diskMi, st.diskLimitMi))}
              {:else}
                <span class="u-muted sv-off">{srv.status === 'stopped' ? 'Offline' : srv.clusterWarning || 'No live stats'}</span>
              {/if}
            </div>
            <div class="sv-state">
              <Status tone={statusTone(srv.status)} busy={isTransitioning(srv.status)}>{srv.status}</Status>
              {#if st?.players}<span class="u-muted u-mono sv-players">{st.players.online}/{st.players.max} players</span>{/if}
            </div>
            <div class="sv-actions">
              {#if canPower}
                {#if srv.status === 'stopped'}
                  <Button size="sm" icon="play" onclick={() => void power(srv, 'start')}>Start</Button>
                {:else}
                  <Button size="sm" variant="ghost" icon="stop" onclick={() => void power(srv, 'stop')}>Stop</Button>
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
  .hl-hero { position: relative; display: grid; grid-template-columns: minmax(0, 1fr) 300px; align-items: end; gap: var(--space-6); min-height: 340px; margin: var(--space-6) var(--space-6) 0; padding: 32px; border-radius: 18px; overflow: hidden; color: white; isolation: isolate; box-shadow: 0 0 0 1px var(--line-strong); }
  .hl-hero-art { position: absolute; inset: 0; z-index: -2; }
  .hl-hero::before { content: ''; position: absolute; inset: 0; z-index: -1; background: linear-gradient(90deg, rgb(0 0 0 / 0.72), rgb(0 0 0 / 0.25) 60%, rgb(0 0 0 / 0.45)), linear-gradient(0deg, rgb(0 0 0 / 0.55), transparent 55%); }
  .hl-eyebrow { margin: 0 0 6px; font-size: 13px; color: rgb(255 255 255 / 0.75); }
  .hl-hero h1 { margin: 0; font-size: 44px; font-weight: 650; line-height: 1.05; letter-spacing: -0.03em; }
  .hl-hero-facts { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 16px; margin-top: 14px; font-size: 14px; color: rgb(255 255 255 / 0.8); }
  .hl-big { font-size: 16px; color: white; }
  .hl-big strong { font-size: 26px; font-weight: 650; font-variant-numeric: tabular-nums; }
  .hl-hero-addr { display: flex; align-items: center; gap: 10px; margin-top: 16px; font-size: 13px; color: rgb(255 255 255 / 0.75); }
  .hl-hero-addr :global(.u-copy) { background: rgb(255 255 255 / 0.12); color: white; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.2); }
  .hl-hero-actions { display: flex; gap: 8px; margin-top: 20px; }
  .hl-hero-actions :global(.u-btn:not(.u-btn-primary)) { background: rgb(255 255 255 / 0.14); color: white; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.22); }
  .hl-hero-stats { display: flex; flex-direction: column; gap: 12px; padding: 16px; border-radius: 12px; background: rgb(0 0 0 / 0.35); backdrop-filter: blur(10px); box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.12); }
  .hl-hero-stats .sv-res-head, .hl-hero-stats .sv-res-num { color: rgb(255 255 255 / 0.85); }
  .hl-hero-stats .sv-track { background: rgb(255 255 255 / 0.18); }

  .hl-pill { display: inline-flex; align-items: center; gap: 6px; height: 24px; padding: 0 10px; border-radius: 12px; background: rgb(255 255 255 / 0.16); color: white; font-size: 12px; font-weight: 500; }
  .hl-pill.is-over { position: absolute; top: 10px; left: 10px; background: rgb(0 0 0 / 0.5); backdrop-filter: blur(6px); }
  .hl-dot { width: 7px; height: 7px; border-radius: 50%; background: var(--success); }
  [data-s='stopped'] > .hl-dot { background: rgb(255 255 255 / 0.55); }
  [data-s='degraded'] > .hl-dot, [data-s='starting'] > .hl-dot { background: var(--warning); }
  [data-s='failed'] > .hl-dot, .hl-dot.is-bad { background: var(--danger); }

  .hl-strip { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); margin: var(--space-4) var(--space-6) 0; border-radius: var(--radius-lg); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); }
  .hl-strip > div { display: flex; align-items: baseline; gap: 8px; padding: 14px 18px; }
  .hl-strip > div + div { border-left: 1px solid var(--line); }
  .hl-strip strong { font-size: 22px; font-weight: 650; font-variant-numeric: tabular-nums; }
  .hl-strip span { font-size: 13px; color: var(--ink-muted); }
  .hl-strip .is-bad strong { color: var(--danger); }

  .hl-trouble { display: flex; align-items: center; gap: 10px; margin: var(--space-2) var(--space-6) 0; padding: 10px 14px; border-radius: var(--radius-md); background: color-mix(in srgb, var(--danger) 8%, var(--bg-100)); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--danger) 30%, var(--line-strong)); color: var(--ink); font-size: 13px; text-decoration: none; }
  .hl-trouble span:not(.hl-dot) { flex: 1; color: var(--ink-muted); }
  .hl-trouble:hover { background: color-mix(in srgb, var(--danger) 12%, var(--bg-100)); }

  .hl-head { display: flex; align-items: center; justify-content: space-between; gap: var(--space-4); margin: var(--space-8) var(--space-6) var(--space-4); }
  .hl-head h2 { margin: 0; font-size: 20px; font-weight: 600; }
  .hl-head-right { display: flex; align-items: center; gap: var(--space-3); }

  .hl-grid { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: var(--space-4); }
  .hl-card { display: flex; flex-direction: column; border-radius: 14px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); overflow: hidden; transition: box-shadow 140ms ease, transform 140ms ease; }
  .hl-card:hover { box-shadow: inset 0 0 0 1px var(--ink-subtle), 0 12px 28px -18px rgb(0 0 0 / 0.4); transform: translateY(-1px); }
  .hl-cover { position: relative; display: block; aspect-ratio: 16 / 9; overflow: hidden; }
  .hl-cover :global(.ga) { transition: transform 400ms ease, filter 240ms ease; }
  .hl-card:hover .hl-cover :global(.ga) { transform: scale(1.04); }
  .hl-cover:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .hl-players { position: absolute; right: 10px; bottom: 8px; color: white; font-size: 13px; text-shadow: 0 1px 6px rgb(0 0 0 / 0.6); }
  .hl-players strong { font-size: 22px; font-weight: 650; }
  .hl-card-body { display: flex; align-items: flex-start; justify-content: space-between; gap: 8px; padding: 12px 12px 4px 14px; }
  .hl-card-title { display: flex; flex-direction: column; min-width: 0; }
  .hl-card-title a { color: var(--ink); text-decoration: none; }
  .hl-card-title a:hover { text-decoration: underline; }
  .hl-card-title span { font-size: 12px; color: var(--ink-muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .hl-card-actions { display: flex; gap: 2px; flex: none; }
  .hl-card-foot { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 6px 12px 12px 14px; }
  .hl-mini { font-size: 12px; color: var(--ink-muted); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .hl-card[data-s='stopped'] .hl-card-title strong { color: var(--ink-muted); }

  @media (max-width: 960px) {
    .hl-hero { grid-template-columns: 1fr; min-height: 300px; padding: 24px; }
    .hl-strip { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  }
  .sv-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; border: 1px solid var(--line-strong); border-radius: var(--radius-lg); background: var(--bg-100); overflow: hidden; }
  .sv-row {
    position: relative;
    display: grid;
    grid-template-columns: minmax(200px, 1.2fr) 190px minmax(320px, 2.4fr) 110px auto;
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
  .sv-stats { display: grid; grid-template-columns: repeat(3, 1fr); gap: var(--space-3); }
  .sv-off { grid-column: 1 / -1; font-size: 13px; }
  .sv-res { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .sv-res-num { font-family: var(--font-figure); font-variant-numeric: tabular-nums; color: var(--ink); }
  .sv-res-head { display: flex; justify-content: space-between; gap: var(--space-2); font-size: 11px; color: var(--ink-muted); white-space: nowrap; }
  .sv-track { height: 4px; border-radius: 2px; background: var(--bg-300); overflow: hidden; }
  .sv-fill { height: 100%; background: var(--accent); transition: width 400ms ease; }
  .sv-fill.is-warn { background: var(--warning); }
  .sv-fill.is-crit { background: var(--danger); }
  .sv-state { display: flex; flex-direction: column; gap: 2px; }
  .sv-players { font-size: 11px; }
  .sv-actions { display: flex; gap: var(--space-1); justify-content: flex-end; }
  @media (max-width: 1100px) {
    .sv-row { grid-template-columns: 1fr auto; }
    .sv-addr, .sv-stats { grid-column: 1 / -1; }
    .sv-state { grid-row: 1; grid-column: 2; }
    .sv-actions { grid-column: 1 / -1; justify-content: flex-start; }
  }
</style>
