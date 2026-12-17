<script lang="ts">
  import { pollVisible } from '$lib/poll.js';
  import {
    Button,
    Callout,
    EmptyState,
    Inspector,
    PageHeader,
    Status
  } from '@aelytud/kronos-ui';
  import { refreshNodes, syncServerAlerts } from '$lib/state/session.svelte.js';
  import { fade } from 'svelte/transition';
  import { api } from '$lib/api/client.js';
  import {
    bytesOf,
    coresOf,
    formatCores,
    formatMemory,
    parseCpuMillicores,
    parseMemoryBytes,
    type ClusterNode,
    type NodeWorkload,
    type Server
  } from '$lib/types/halcyon.js';

  let nodes = $state<ClusterNode[]>([]);
  let servers = $state<Server[]>([]);
  let connected = $state(false);
  let loaded = $state(false);
  let infoMessage = $state<string | null>(null);
  let selectedName = $state<string | null>(null);

  async function loadNodes(): Promise<void> {
    try {
      const [res, list] = await Promise.all([
        refreshNodes(),
        api.get<Server[]>('/servers').catch(() => null)
      ]);
      connected = res.clusterConnected;
      infoMessage = res.message || null;
      nodes = res.nodes;
      if (list) {
        servers = list;
        syncServerAlerts(list);
      }
    } catch (err) {
      infoMessage = err instanceof Error ? err.message : 'Failed loading nodes';
    } finally {
      loaded = true;
    }
  }

  $effect(() => pollVisible(loadNodes, 15_000));

  const byId = $derived(new Map(servers.map((s) => [s.id, s])));
  const selected = $derived(nodes.find((n) => n.name === selectedName) ?? null);

  /** Pods with a Halcyon server behind them, and everything else (system, other apps). */
  function split(n: ClusterNode): { games: NodeWorkload[]; other: NodeWorkload[] } {
    const w = n.workloads ?? [];
    return { games: w.filter((p) => p.serverId), other: w.filter((p) => !p.serverId) };
  }

  function serverLabel(p: NodeWorkload): string {
    const s = p.serverId ? byId.get(p.serverId) : undefined;
    return s?.name ?? p.serverSlug ?? p.name;
  }

  interface Seg {
    key: string;
    label: string;
    value: number;
    kind: 'game' | 'other';
  }

  /** Segments for one resource bar: each game server on its own, the rest as one grey block. */
  function segments(n: ClusterNode, res: 'cpu' | 'mem'): Seg[] {
    const pick = (p: NodeWorkload) => (res === 'cpu' ? p.cpuRequestMilli : p.memoryRequestBytes);
    const { games, other } = split(n);
    const segs: Seg[] = games
      .filter((p) => pick(p) > 0)
      .map((p) => ({ key: p.namespace + '/' + p.name, label: serverLabel(p), value: pick(p), kind: 'game' }));
    const rest = other.reduce((a, p) => a + pick(p), 0);
    if (rest > 0) segs.push({ key: 'other', label: 'System and other pods', value: rest, kind: 'other' });
    return segs;
  }

  function totals(n: ClusterNode, res: 'cpu' | 'mem') {
    const total =
      res === 'cpu'
        ? n.cpuAllocatableMilli || parseCpuMillicores(n.cpuCapacity)
        : n.memoryAllocatableBytes || parseMemoryBytes(n.memoryCapacity);
    const reserved = res === 'cpu' ? (n.cpuRequestedMilli ?? 0) : (n.memoryRequestedBytes ?? 0);
    const used = res === 'cpu' ? n.cpuUsageMilli : n.memoryUsageBytes;
    const fmt = res === 'cpu' ? coresOf : bytesOf;
    return {
      total,
      reserved,
      used: used ?? null,
      free: Math.max(0, total - reserved),
      pct: total > 0 ? Math.min(100, (reserved / total) * 100) : 0,
      usedPct: total > 0 && used != null ? Math.min(100, (used / total) * 100) : null,
      fmt
    };
  }

  const hasBreakdown = $derived(nodes.some((n) => (n.workloads?.length ?? 0) > 0));

  /** Cluster totals for the summary line. */
  const cluster = $derived.by(() => {
    const up = nodes.filter((n) => n.ready);
    const sum = (res: 'cpu' | 'mem', k: 'total' | 'reserved' | 'used') =>
      up.reduce((acc, n) => acc + (totals(n, res)[k] ?? 0), 0);
    const hasUse = up.some((n) => n.cpuUsageMilli != null);
    return {
      ready: up.length,
      cpu: { total: sum('cpu', 'total'), reserved: sum('cpu', 'reserved'), used: hasUse ? sum('cpu', 'used') : null },
      mem: { total: sum('mem', 'total'), reserved: sum('mem', 'reserved'), used: hasUse ? sum('mem', 'used') : null },
      servers: nodes.reduce((acc, n) => acc + split(n).games.length, 0),
      pods: nodes.reduce((acc, n) => acc + (n.workloads?.length ?? 0), 0)
    };
  });

  /** Short warnings for a node row: pressure, unschedulable taints. */
  function flags(n: ClusterNode): string[] {
    const out: string[] = [];
    for (const c of n.conditions ?? []) if (c.kind in PRESSURE && c.status === 'True') out.push(`${PRESSURE[c.kind]} pressure`);
    if ((n.taints ?? []).some((t) => t.endsWith(':NoSchedule') && !t.startsWith('node-role'))) out.push('No new pods');
    return out;
  }
  const pct = (v: number, t: number) => (t > 0 ? Math.min(100, (v / t) * 100) : 0);

  /** "3 days", "5 hours": how long ago an RFC 3339 time was. */
  function since(iso?: string | null): string {
    if (!iso) return '';
    const s = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000);
    const u: [number, string][] = [[86400, 'day'], [3600, 'hour'], [60, 'minute']];
    for (const [sec, w] of u) if (s >= sec) { const v = Math.floor(s / sec); return `${v} ${w}${v === 1 ? '' : 's'}`; }
    return 'a moment';
  }
  const PRESSURE: Record<string, string> = { MemoryPressure: 'Memory', DiskPressure: 'Disk', PIDPressure: 'Processes', NetworkUnavailable: 'Network' };

  /** Cluster-wide: the biggest server that would still fit on one node right now. */
  const bestFit = $derived.by(() => {
    let cpu = 0;
    let mem = 0;
    for (const n of nodes) {
      if (!n.ready) continue;
      const c = totals(n, 'cpu');
      const m = totals(n, 'mem');
      if (c.free > cpu) {
        cpu = c.free;
        mem = m.free;
      }
    }
    return { cpu, mem };
  });
</script>

{#snippet bar(n: ClusterNode, res: 'cpu' | 'mem')}
  {@const t = totals(n, res)}
  {@const segs = segments(n, res)}
  {@const game = segs.filter((x) => x.kind === 'game').reduce((a, x) => a + x.value, 0)}
  {@const other = Math.max(0, t.reserved - game)}
  <span class="nd-meter" data-full={t.pct >= 90 ? 'true' : undefined}>
    <span class="nd-meter-num"><strong>{t.fmt(t.free)}</strong> free <span>of {t.fmt(t.total)}</span></span>
    <span class="nd-track" title="Game servers {t.fmt(game)} · other {t.fmt(other)} · free {t.fmt(t.free)}{t.used != null ? ` · in use now ${t.fmt(t.used)}` : ''}">
      <span class="nd-fill" data-kind="game" style:width="{pct(game, t.total)}%"></span>
      <span class="nd-fill" data-kind="other" style:width="{pct(other, t.total)}%"></span>
      {#if t.usedPct != null}<span class="nd-use" style:left="{t.usedPct}%"></span>{/if}
    </span>
  </span>
{/snippet}

<div style="display: flex; flex: 1; min-width: 0; min-height: 0">
  <div class="u-main-col">
    <PageHeader
      title="Nodes"
      description="A server starts only on a node with enough CPU and memory that is not reserved yet."
      meta={connected ? [] : [{ value: 'Cluster not reachable', tone: 'warning' }]}
    >
      {#snippet actions()}
        <Button size="sm" variant="ghost" icon="refresh" aria-label="Refresh" onclick={loadNodes} />
      {/snippet}
    </PageHeader>

    <div class="u-main-body">
      {#if infoMessage}
        <Callout tone="warning" word="Cluster">{infoMessage}</Callout>
      {/if}

      {#if nodes.length === 0}
        {#if loaded}
          <EmptyState
            align="start"
            title="No Kubernetes nodes visible"
            description="Run Halcyon inside your cluster or give it a kubeconfig to see what each node has and what runs where."
          />
        {/if}
      {:else}
        <div class="nd-wrap">
        <section class="nd-sum" aria-label="Cluster">
          <div class="nd-sum-item">
            <span class="nd-sum-k">Nodes</span>
            <span class="nd-sum-v">{cluster.ready}{" "}<small>of {nodes.length} ready</small></span>
          </div>
          <div class="nd-sum-item">
            <span class="nd-sum-k">CPU reserved</span>
            <span class="nd-sum-v">{Math.round(pct(cluster.cpu.reserved, cluster.cpu.total))} %{" "}<small>of {coresOf(cluster.cpu.total)}</small></span>
            {#if cluster.cpu.used != null}<span class="nd-sum-s">{Math.round(pct(cluster.cpu.used, cluster.cpu.total))} % busy right now</span>{/if}
          </div>
          <div class="nd-sum-item">
            <span class="nd-sum-k">Memory reserved</span>
            <span class="nd-sum-v">{Math.round(pct(cluster.mem.reserved, cluster.mem.total))} %{" "}<small>of {bytesOf(cluster.mem.total)}</small></span>
            {#if cluster.mem.used != null}<span class="nd-sum-s">{Math.round(pct(cluster.mem.used, cluster.mem.total))} % in use right now</span>{/if}
          </div>
          <div class="nd-sum-item">
            <span class="nd-sum-k">Largest server that fits</span>
            <span class="nd-sum-v">{coresOf(bestFit.cpu)}{" "}<small>· {bytesOf(bestFit.mem)}</small></span>
            <span class="nd-sum-s">{cluster.servers} {cluster.servers === 1 ? 'server' : 'servers'} and {cluster.pods} pods running</span>
          </div>
        </section>

        <div class="nd-list-head">
          <h2>All nodes</h2>
          {#if hasBreakdown}
            <p class="nd-legend">
              <span><i data-kind="game"></i>Game servers</span>
              <span><i data-kind="other"></i>Everything else</span>
              <span><i data-kind="use"></i>In use now</span>
            </p>
          {/if}
        </div>

        <div class="nd-rows" role="grid" aria-label="Nodes">
          <div class="nd-row nd-row-head" role="row">
            <span role="columnheader">Node</span>
            <span role="columnheader">CPU</span>
            <span role="columnheader">Memory</span>
            <span role="columnheader" class="nd-num">Pods</span>
            <span role="columnheader" class="nd-num">Servers</span>
            <span role="columnheader">Up for</span>
          </div>
          {#each nodes as n (n.name)}
            {@const { games } = split(n)}
            {@const warn = flags(n)}
            <button
              type="button"
              role="row"
              class="nd-row"
              class:is-down={!n.ready}
              aria-selected={selected?.name === n.name}
              onclick={() => (selectedName = selected?.name === n.name ? null : n.name)}
            >
              <span class="nd-node" role="cell">
                <span class="nd-dot" data-ok={n.ready && warn.length === 0 ? 'true' : n.ready ? 'warn' : 'false'}></span>
                <span class="nd-node-text">
                  <strong>{n.name}</strong>
                  <span>{[(n.roles.length ? n.roles : ['worker']).join(', '), n.internalIp].filter(Boolean).join(' · ')}</span>
                </span>
              </span>
              {#if n.ready}
                <span role="cell">{@render bar(n, 'cpu')}</span>
                <span role="cell">{@render bar(n, 'mem')}</span>
                <span role="cell" class="nd-num">{n.workloads?.length ?? 0}{#if n.podsAllocatable}{" "}<small>/ {n.podsAllocatable}</small>{/if}</span>
                <span role="cell" class="nd-num">{hasBreakdown ? games.length : ''}</span>
                <span role="cell" class="nd-up">
                  {n.readySince ? since(n.readySince) : ''}
                  {#each warn as w (w)}<span class="nd-flag">{w}</span>{/each}
                </span>
              {:else}
                <span role="cell" class="nd-off">Not ready. Nothing can start here until the node is back.</span>
              {/if}
            </button>
          {/each}
        </div>

        </div>

        {#if !hasBreakdown && connected}
          <p class="nd-legend">Which server reserves what needs permission to list pods. Update the Halcyon Helm chart to get it.</p>
        {/if}
      {/if}
    </div>
  </div>

  {#if selected}
    {@const { games, other } = split(selected)}
    {@const c = totals(selected, 'cpu')}
    {@const m = totals(selected, 'mem')}
    {@const podCount = selected.workloads?.length ?? 0}
    {@const problems = (selected.conditions ?? []).filter((x) => x.kind !== 'Ready' && x.status === 'True')}
    <Inspector
      title={selected.name}
      subtitle={[selected.internalIp, selected.architecture, selected.roles.length ? selected.roles.join(', ') : 'worker'].filter(Boolean).join(' · ')}
      widthKey="halcyon-nodes"
      onclose={() => (selectedName = null)}
    >
      {#snippet status()}
        <Status tone={selected.ready ? 'success' : 'danger'}>{selected.ready ? 'Ready' : 'Not ready'}</Status>
      {/snippet}

      <div class="u-section" in:fade={{ duration: 160 }}>
        <h2 class="u-section-title">Room</h2>
        <table class="nd-room">
          <thead><tr><th></th><th>Reserved</th><th>Free</th><th>In use</th></tr></thead>
          <tbody>
            <tr><th>CPU</th><td>{coresOf(c.reserved)}</td><td>{coresOf(c.free)}</td><td>{c.used != null ? coresOf(c.used) : ''}</td></tr>
            <tr><th>Memory</th><td>{bytesOf(m.reserved)}</td><td>{bytesOf(m.free)}</td><td>{m.used != null ? bytesOf(m.used) : ''}</td></tr>
            {#if selected.podsAllocatable}
              <tr><th>Pods</th><td>{podCount}</td><td>{Math.max(0, selected.podsAllocatable - podCount)}</td><td></td></tr>
            {/if}
          </tbody>
        </table>
        <p class="nd-note">Reserved decides whether a new server fits; in use is what the node really does right now.</p>
      </div>

      <div class="u-section">
        <h2 class="u-section-title">Health</h2>
        <ul class="nd-health">
          <li><span class="nd-dot" data-ok={selected.ready ? 'true' : 'false'}></span>{selected.ready ? `Ready for ${since(selected.readySince)}` : 'Not ready'}</li>
          {#each Object.entries(PRESSURE) as [kind, word] (kind)}
            {@const cond = (selected.conditions ?? []).find((x) => x.kind === kind)}
            {#if cond}
              <li><span class="nd-dot" data-ok={cond.status === 'True' ? 'false' : 'true'}></span>{word}: {cond.status === 'True' ? (cond.message || 'under pressure') : 'fine'}</li>
            {/if}
          {/each}
        </ul>
        {#if problems.length === 0 && selected.ready}<p class="nd-note">No pressure on memory, disk or processes.</p>{/if}
      </div>

      <div class="u-section">
        <h2 class="u-section-title">Game servers here</h2>
        {#if games.length === 0}
          <p class="nd-none">No Halcyon servers are running here.</p>
        {:else}
          <ul class="nd-list">
            {#each games as p (p.name)}
              <li>
                <a href={p.serverId ? `/servers/${p.serverId}` : undefined} class="nd-li-name">{serverLabel(p)}</a>
                <span class="nd-li-meta">
                  {#if p.phase !== 'Running'}<span class="nd-bad">{p.phase}</span>{:else if p.startedAt}up {since(p.startedAt)}{/if}{#if p.restarts} · {p.restarts} {p.restarts === 1 ? 'restart' : 'restarts'}{/if}
                </span>
                <span class="nd-li-res">{coresOf(p.cpuRequestMilli)} · {bytesOf(p.memoryRequestBytes)}</span>
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      {#if other.length}
        {@const big = other.filter((p) => p.cpuRequestMilli > 0 || p.memoryRequestBytes > 0).slice(0, 8)}
        <div class="u-section">
          <h2 class="u-section-title">Largest other workloads</h2>
          <ul class="nd-list">
            {#each big as p (p.namespace + p.name)}
              <li>
                <span class="nd-li-name is-muted" title={p.namespace + '/' + p.name}>{p.name}<small>{p.namespace}</small></span>
                <span class="nd-li-res">{coresOf(p.cpuRequestMilli)} · {bytesOf(p.memoryRequestBytes)}</span>
              </li>
            {/each}
          </ul>
          {#if other.length > big.length}<p class="nd-none">{other.length - big.length} more, smaller or without reservations.</p>{/if}
        </div>
      {/if}

      <div class="u-section">
        <h2 class="u-section-title">System</h2>
        <dl class="u-kv">
          <dt>Capacity</dt><dd>{formatCores(selected.cpuCapacity)} · {formatMemory(selected.memoryCapacity)}</dd>
          {#if selected.ephemeralStorageCapacityBytes}<dt>Local disk</dt><dd>{bytesOf(selected.ephemeralStorageAllocatableBytes ?? selected.ephemeralStorageCapacityBytes)} usable of {bytesOf(selected.ephemeralStorageCapacityBytes)}</dd>{/if}
          {#if selected.osImage}<dt>System</dt><dd>{selected.osImage}</dd>{/if}
          {#if selected.kernelVersion}<dt>Kernel</dt><dd class="is-mono">{selected.kernelVersion}</dd>{/if}
          {#if selected.containerRuntime}<dt>Runtime</dt><dd class="is-mono">{selected.containerRuntime}</dd>{/if}
          <dt>Kubelet</dt><dd class="is-mono">{selected.kubeletVersion || 'unknown'}</dd>
          {#if selected.createdAt}<dt>Joined</dt><dd>{since(selected.createdAt)} ago</dd>{/if}
        </dl>
      </div>

      {#if selected.taints?.length}
        <div class="u-section">
          <h2 class="u-section-title">Taints</h2>
          <p class="nd-note">Only pods that tolerate these may start here.</p>
          <ul class="nd-tags">{#each selected.taints as t (t)}<li class="is-mono">{t}</li>{/each}</ul>
        </div>
      {/if}

      <details class="nd-labels">
        <summary>Labels ({Object.keys(selected.labels).length})</summary>
        <dl class="u-kv">
          {#each Object.entries(selected.labels) as [key, val] (key)}
            <dt class="is-mono">{key}</dt>
            <dd class="is-mono">{val}</dd>
          {/each}
        </dl>
      </details>
    </Inspector>
  {/if}
</div>

<style>
  .nd-wrap { container-type: inline-size; }
  .nd-sum { display: grid; grid-template-columns: repeat(4, 1fr); gap: 1px; margin-bottom: var(--space-8); border-radius: var(--radius-lg); background: var(--line); box-shadow: 0 0 0 1px var(--line); overflow: hidden; }
  .nd-sum-item { display: flex; flex-direction: column; gap: 4px; padding: 16px 18px; background: var(--bg-000); }
  .nd-sum-k { font-size: 13px; color: var(--ink-muted); }
  .nd-sum-v { font-size: 22px; font-weight: 600; letter-spacing: -0.01em; font-variant-numeric: tabular-nums; }
  .nd-sum-v small { font-size: 13px; font-weight: 400; color: var(--ink-muted); letter-spacing: 0; }
  .nd-sum-s { font-size: 12px; color: var(--ink-subtle); }

  .nd-list-head { display: flex; flex-wrap: wrap; align-items: baseline; justify-content: space-between; gap: 8px 24px; margin-bottom: var(--space-3); }
  .nd-list-head h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .nd-legend { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 16px; margin: 0; font-size: 12px; color: var(--ink-muted); }
  .nd-legend span { display: inline-flex; align-items: center; gap: 6px; }
  .nd-legend i { width: 10px; height: 6px; border-radius: 2px; }
  .nd-legend i[data-kind='game'] { background: var(--accent); }
  .nd-legend i[data-kind='other'] { background: var(--ink-subtle); }
  .nd-legend i[data-kind='use'] { width: 2px; height: 10px; border-radius: 1px; background: var(--ink); }

  .nd-rows { display: flex; flex-direction: column; border-radius: var(--radius-lg); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); overflow: hidden; }
  .nd-row { display: grid; grid-template-columns: minmax(190px, 1.2fr) minmax(170px, 1fr) minmax(170px, 1fr) 76px 64px minmax(110px, 0.8fr); align-items: center; gap: 28px; padding: 12px 18px; border: 0; border-top: 1px solid var(--line); background: none; color: inherit; font: inherit; text-align: left; }
  .nd-row-head { padding-block: 9px; border-top: 0; font-size: 12px; color: var(--ink-muted); background: var(--bg-000); box-shadow: inset 0 -1px 0 var(--line-strong); }
  button.nd-row { cursor: pointer; transition: background-color 120ms ease; }
  button.nd-row:hover, button.nd-row[aria-selected='true'] { background: var(--bg-200); }
  button.nd-row:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .nd-node { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .nd-node-text { display: flex; flex-direction: column; min-width: 0; }
  .nd-node-text strong { font-size: 14px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nd-node-text span { font-size: 12px; color: var(--ink-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .nd-row.is-down .nd-node-text strong { color: var(--ink-muted); }
  .nd-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--success); flex: none; }
  .nd-dot[data-ok='warn'] { background: var(--warning); }
  .nd-dot[data-ok='false'] { background: var(--danger); }
  .nd-off { grid-column: 2 / -1; font-size: 13px; color: var(--ink-muted); }
  .nd-bad { color: var(--danger); }
  .nd-num { text-align: right; font-size: 13px; font-variant-numeric: tabular-nums; }
  .nd-num small { color: var(--ink-subtle); font-size: 12px; }
  .nd-up { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; font-size: 13px; color: var(--ink-muted); }
  .nd-flag { padding: 1px 6px; border-radius: 4px; font-size: 11px; color: var(--warning); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--warning) 45%, transparent); }

  .nd-meter { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .nd-meter-num { font-size: 13px; color: var(--ink-muted); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .nd-meter-num strong { color: var(--ink); font-weight: 600; }
  .nd-meter-num span { color: var(--ink-subtle); }
  .nd-meter[data-full] .nd-meter-num strong { color: var(--warning); }
  .nd-track { position: relative; display: flex; height: 6px; border-radius: 3px; background: var(--bg-300); }
  .nd-fill { height: 100%; flex: none; transition: width 400ms cubic-bezier(0.2, 0.8, 0.2, 1); }
  .nd-fill:first-child { border-radius: 3px 0 0 3px; }
  .nd-fill[data-kind='game'] { background: var(--accent); }
  .nd-fill[data-kind='other'] { background: var(--ink-subtle); }
  .nd-use { position: absolute; top: -3px; width: 2px; height: 12px; margin-left: -1px; border-radius: 1px; background: var(--ink); }

  @container (max-width: 760px) {
    .nd-sum { grid-template-columns: repeat(2, 1fr); }
  }
  @container (max-width: 980px) {
    .nd-row { grid-template-columns: minmax(150px, 1.1fr) 1fr 1fr 64px; gap: 20px; }
    .nd-row > :nth-child(5), .nd-row > :nth-child(6) { display: none; }
  }
  @container (max-width: 560px) {
    .nd-row { grid-template-columns: 1fr 1fr; gap: 10px 16px; }
    .nd-row-head, .nd-row > :nth-child(4) { display: none; }
    .nd-node, .nd-off { grid-column: 1 / -1; }
  }

  .nd-room { width: 100%; border-collapse: collapse; font-size: 13px; font-variant-numeric: tabular-nums; }
  .nd-room th, .nd-room td { padding: 7px 0; text-align: right; border-bottom: 1px solid var(--line); }
  .nd-room th:first-child { text-align: left; font-weight: 500; color: var(--ink); }
  .nd-room thead th { font-weight: 400; color: var(--ink-muted); }
  .nd-note { margin: 8px 0 0; font-size: 12px; line-height: 18px; color: var(--ink-subtle); }
  .nd-health { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; font-size: 13px; }
  .nd-health li { display: flex; align-items: center; gap: 10px; }
  .nd-tags { list-style: none; margin: 8px 0 0; padding: 0; display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--ink-muted); }
  .nd-labels summary { cursor: pointer; font-size: 13px; color: var(--ink-muted); }
  .nd-labels summary:hover { color: var(--ink); }
  .nd-labels .u-kv { margin-top: 10px; }

  .nd-none { font-size: 13px; color: var(--ink-subtle); margin: 0; }
  .nd-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .nd-list li { display: flex; align-items: center; gap: 8px; padding: 8px 0; border-bottom: 1px solid var(--line); font-size: 13px; }
  .nd-li-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--ink); }
  a.nd-li-name:hover { color: var(--accent); }
  .nd-li-name.is-muted { color: var(--ink-muted); }
  .nd-li-name small { margin-left: 6px; color: var(--ink-subtle); font-size: 12px; }
  .nd-li-meta { font-size: 12px; color: var(--ink-subtle); white-space: nowrap; }
  .nd-li-res { font-variant-numeric: tabular-nums; font-size: 13px; color: var(--ink-muted); white-space: nowrap; }
</style>
