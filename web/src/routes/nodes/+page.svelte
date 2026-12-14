<script lang="ts">
  import {
    Button,
    Callout,
    EmptyState,
    Inspector,
    PageHeader,
    Status
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import {
    bytesOf,
    coresOf,
    formatCores,
    formatMemory,
    parseCpuMillicores,
    parseMemoryBytes,
    type ClusterNode,
    type NodesResponse,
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
        api.get<NodesResponse>('/nodes'),
        api.get<Server[]>('/servers').catch(() => [] as Server[])
      ]);
      connected = res.clusterConnected;
      infoMessage = res.message || null;
      nodes = res.nodes;
      servers = list;
    } catch (err) {
      infoMessage = err instanceof Error ? err.message : 'Failed loading nodes';
    } finally {
      loaded = true;
    }
  }

  $effect(() => {
    void loadNodes();
    const t = setInterval(() => void loadNodes(), 15_000);
    return () => clearInterval(t);
  });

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

{#snippet meter(n: ClusterNode, res: 'cpu' | 'mem')}
  {@const t = totals(n, res)}
  {@const segs = segments(n, res)}
  <div class="nd-res" data-full={n.ready && t.pct >= 90 ? 'true' : undefined}>
    <span class="nd-res-num"><strong>{t.fmt(t.reserved)}</strong> of {t.fmt(t.total)}</span>
    <span class="nd-bar" role="img" aria-label="{res === 'cpu' ? 'CPU' : 'Memory'}: {t.fmt(t.reserved)} of {t.fmt(t.total)} reserved">
      {#if hasBreakdown}
        {#each segs as s (s.key)}
          <span class="nd-seg" data-kind={s.kind} style:width="{t.total > 0 ? (s.value / t.total) * 100 : 0}%" title="{s.label}: {t.fmt(s.value)}"></span>
        {/each}
      {:else}
        <span class="nd-seg" data-kind="game" style:width="{t.pct}%"></span>
      {/if}
    </span>
  </div>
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
        <p class="nd-fit">
          The largest new server that fits right now has <strong>{coresOf(bestFit.cpu)}</strong> and <strong>{bytesOf(bestFit.mem)}</strong>.
        </p>

        <div class="nd-table" role="grid" aria-label="Nodes">
          <div class="nd-row nd-head" role="row">
            <span role="columnheader">Node</span>
            <span role="columnheader">CPU reserved</span>
            <span role="columnheader">Memory reserved</span>
            <span role="columnheader">Free</span>
            <span role="columnheader" class="nd-num">Servers</span>
          </div>
          {#each nodes as n (n.name)}
            {@const { games } = split(n)}
            {@const c = totals(n, 'cpu')}
            {@const m = totals(n, 'mem')}
            <button
              type="button"
              role="row"
              class="nd-row"
              class:is-down={!n.ready}
              aria-selected={selected?.name === n.name}
              onclick={() => (selectedName = selected?.name === n.name ? null : n.name)}
            >
              <span class="nd-node" role="cell">
                <strong>{n.name}</strong>
                <span>{#if !n.ready}<span class="nd-bad">Not ready</span>{' · '}{/if}{(n.roles.length ? n.roles : ['worker']).join(', ')}</span>
              </span>
              {#if n.ready}
                <span role="cell">{@render meter(n, 'cpu')}</span>
                <span role="cell">{@render meter(n, 'mem')}</span>
                <span role="cell" class="nd-free">{coresOf(c.free)} · {bytesOf(m.free)}</span>
              {:else}
                <span role="cell" class="nd-off">Nothing can start here until the node is back.</span>
              {/if}
              <span role="cell" class="nd-num">{hasBreakdown ? games.length : ''}</span>
            </button>
          {/each}
        </div>

        {#if hasBreakdown}
          <p class="nd-legend">
            <span><i data-kind="game"></i>Game servers</span>
            <span><i data-kind="other"></i>System and other apps</span>
            <span class="nd-legend-hint">Select a node to see what runs on it.</span>
          </p>
        {:else if connected}
          <p class="nd-legend">Which server reserves what needs permission to list pods. Update the Halcyon Helm chart to get it.</p>
        {/if}
      {/if}
    </div>
  </div>

  {#if selected}
    {@const { games, other } = split(selected)}
    <Inspector title={selected.name} subtitle={selected.osImage || 'Kubernetes node'} onclose={() => (selectedName = null)}>
      {#snippet status()}
        <Status tone={selected.ready ? 'success' : 'danger'}>{selected.ready ? 'Ready' : 'Not ready'}</Status>
      {/snippet}

      <div class="u-section">
        <h2 class="u-section-title">Game servers on this node</h2>
        {#if games.length === 0}
          <p class="nd-none">No Halcyon servers are running here.</p>
        {:else}
          <ul class="nd-list">
            {#each games as p (p.name)}
              <li>
                <a href={p.serverId ? `/servers/${p.serverId}` : undefined} class="nd-li-name">{serverLabel(p)}</a>
                {#if p.phase !== 'Running'}<span class="nd-bad">{p.phase}</span>{/if}
                <span class="nd-li-res">{coresOf(p.cpuRequestMilli)} · {bytesOf(p.memoryRequestBytes)}</span>
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      {#if other.length}
        <div class="u-section">
          <h2 class="u-section-title">Other pods ({other.length})</h2>
          <ul class="nd-list">
            {#each other.filter((p) => p.cpuRequestMilli > 0 || p.memoryRequestBytes > 0) as p (p.namespace + p.name)}
              <li>
                <span class="nd-li-name is-muted" title={p.namespace + '/' + p.name}>{p.name}<small>{p.namespace}</small></span>
                <span class="nd-li-res">{coresOf(p.cpuRequestMilli)} · {bytesOf(p.memoryRequestBytes)}</span>
              </li>
            {/each}
          </ul>
          {#if other.some((p) => p.cpuRequestMilli === 0 && p.memoryRequestBytes === 0)}
            <p class="nd-none">
              {other.filter((p) => p.cpuRequestMilli === 0 && p.memoryRequestBytes === 0).length} more without reservations.
            </p>
          {/if}
        </div>
      {/if}

      <div class="u-section">
        <h2 class="u-section-title">Node</h2>
        <dl class="u-kv">
          <dt>Capacity</dt>
          <dd>{formatCores(selected.cpuCapacity)} · {formatMemory(selected.memoryCapacity)}</dd>
          {#if selected.cpuUsageMilli != null || selected.memoryUsageBytes != null}
            <dt>In use now</dt>
            <dd>{coresOf(selected.cpuUsageMilli ?? 0)} · {bytesOf(selected.memoryUsageBytes ?? 0)}</dd>
          {/if}
          <dt>Kubelet</dt>
          <dd class="is-mono">{selected.kubeletVersion || 'unknown'}</dd>
          {#each Object.entries(selected.labels) as [key, val] (key)}
            <dt class="is-mono">{key}</dt>
            <dd class="is-mono">{val}</dd>
          {/each}
        </dl>
      </div>
    </Inspector>
  {/if}
</div>

<style>
  .nd-fit { margin: 0 0 var(--space-4); font-size: 14px; color: var(--ink-muted); }
  .nd-fit strong { color: var(--ink); font-weight: 600; font-variant-numeric: tabular-nums; }

  .nd-table { display: flex; flex-direction: column; border: 1px solid var(--line-strong); border-radius: var(--radius-lg); background: var(--bg-100); overflow: hidden; }
  .nd-row {
    display: grid;
    grid-template-columns: minmax(180px, 1.1fr) minmax(200px, 1.4fr) minmax(200px, 1.4fr) minmax(130px, 0.8fr) 72px;
    align-items: center;
    gap: var(--space-6);
    padding: 14px var(--space-4);
    border: 0;
    border-top: 1px solid var(--line);
    background: none;
    font: inherit;
    color: inherit;
    text-align: left;
  }
  button.nd-row { cursor: pointer; transition: background-color 120ms ease; }
  button.nd-row:hover { background: var(--bg-200); }
  button.nd-row[aria-selected="true"] { background: var(--bg-200); }
  button.nd-row:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .nd-head { padding-block: 10px; border-top: 0; font-size: 13px; color: var(--ink-muted); background: var(--bg-000); }
  .nd-node { display: flex; flex-direction: column; min-width: 0; }
  .nd-node strong { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nd-node > span { font-size: 13px; color: var(--ink-muted); }
  .nd-bad { color: var(--danger); }
  .nd-row.is-down .nd-node strong { color: var(--ink-muted); }
  .nd-off { grid-column: 2 / 5; font-size: 13px; color: var(--ink-muted); }
  .nd-num { text-align: right; font-variant-numeric: tabular-nums; }
  .nd-free { font-size: 14px; font-variant-numeric: tabular-nums; }

  .nd-res { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .nd-res-num { font-size: 13px; color: var(--ink-muted); font-variant-numeric: tabular-nums; }
  .nd-res-num strong { color: var(--ink); font-weight: 600; }
  .nd-res[data-full] .nd-res-num strong { color: var(--warning); }
  .nd-bar { display: flex; height: 6px; border-radius: 3px; background: var(--data-track, var(--bg-300)); overflow: hidden; }
  .nd-seg { height: 100%; flex: none; box-shadow: inset -1px 0 0 var(--bg-100); }
  .nd-seg[data-kind='game'] { background: var(--accent); }
  .nd-seg[data-kind='other'] { background: var(--ink-subtle); opacity: 0.6; }

  .nd-legend { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 16px; margin: var(--space-3) 0 0; font-size: 13px; color: var(--ink-muted); }
  .nd-legend span { display: inline-flex; align-items: center; gap: 6px; }
  .nd-legend i { width: 10px; height: 6px; border-radius: 2px; }
  .nd-legend i[data-kind='game'] { background: var(--accent); }
  .nd-legend i[data-kind='other'] { background: var(--ink-subtle); opacity: 0.6; }
  .nd-legend-hint { margin-left: auto; }

  @media (max-width: 1000px) {
    .nd-row { grid-template-columns: 1fr 1fr; gap: var(--space-3) var(--space-4); }
    .nd-head { display: none; }
    .nd-node { grid-column: 1 / -1; }
    .nd-num { display: none; }
  }

  .nd-none { font-size: 13px; color: var(--ink-subtle); margin: 0; }
  .nd-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .nd-list li { display: flex; align-items: center; gap: 8px; padding: 8px 0; border-bottom: 1px solid var(--line); font-size: 13px; }
  .nd-li-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--ink); }
  a.nd-li-name:hover { color: var(--accent); }
  .nd-li-name.is-muted { color: var(--ink-muted); }
  .nd-li-name small { margin-left: 6px; color: var(--ink-subtle); font-size: 12px; }
  .nd-li-res { font-variant-numeric: tabular-nums; font-size: 13px; color: var(--ink-muted); white-space: nowrap; }
</style>
