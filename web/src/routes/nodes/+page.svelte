<script lang="ts">
  import {
    Badge,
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
  <div class="nd-meter">
    <div class="nd-meter-head">
      <span class="nd-meter-name">{res === 'cpu' ? 'CPU' : 'Memory'}</span>
      <span class="nd-meter-val">
        <strong>{t.fmt(t.reserved)}</strong> of {t.fmt(t.total)} reserved
      </span>
    </div>
    <div class="nd-bar" data-hot={t.pct >= 90 ? 'true' : undefined} role="img"
      aria-label="{res === 'cpu' ? 'CPU' : 'Memory'}: {t.fmt(t.reserved)} of {t.fmt(t.total)} reserved, {t.fmt(t.free)} free">
      {#if hasBreakdown}
        {#each segs as s (s.key)}
          <span
            class="nd-seg"
            data-kind={s.kind}
            style="width: {t.total > 0 ? (s.value / t.total) * 100 : 0}%"
            title="{s.label}: {t.fmt(s.value)}"
          ></span>
        {/each}
      {:else}
        <span class="nd-seg" data-kind="game" style="width: {t.pct}%"></span>
      {/if}
      {#if t.usedPct != null}
        <span class="nd-used" style="left: {t.usedPct}%" title="In use now: {t.fmt(t.used ?? 0)}"></span>
      {/if}
    </div>
    <div class="nd-meter-sub">
      <span>{t.fmt(t.free)} free</span>
      {#if t.used != null}<span>{t.fmt(t.used)} in use now</span>{/if}
    </div>
  </div>
{/snippet}

<div style="display: flex; flex: 1; min-width: 0; min-height: 0">
  <div class="u-main-col">
    <PageHeader
      breadcrumbs={[{ label: 'Cluster' }]}
      title="Cluster nodes"
      description="What each node has, what is reserved and by which server. A server only starts on a node with enough free (unreserved) CPU and memory."
      meta={connected ? [] : [{ value: 'Cluster not reachable', tone: 'warning' }]}
    >
      {#snippet actions()}
        <Button size="sm" icon="refresh" onclick={loadNodes}>Refresh</Button>
      {/snippet}
    </PageHeader>

    <div class="u-main-body">
      {#if infoMessage}
        <Callout tone="warning" word="Cluster">{infoMessage}</Callout>
      {/if}

      {#if nodes.length === 0}
        {#if loaded}
          <EmptyState
            title="No Kubernetes nodes visible"
            description="Run Halcyon inside your cluster or provide a valid kubeconfig to see node capacity and what runs where."
          />
        {/if}
      {:else}
        <div class="nd-fit">
          <span class="nd-fit-label">Largest server that fits right now</span>
          <strong>{coresOf(bestFit.cpu)}</strong>
          <span class="nd-fit-sep">·</span>
          <strong>{bytesOf(bestFit.mem)}</strong>
          {#if hasBreakdown}
            <span class="nd-legend">
              <span><i data-kind="game"></i>Game servers</span>
              <span><i data-kind="other"></i>System and other pods</span>
              <span><i data-kind="used"></i>In use now</span>
            </span>
          {/if}
        </div>

        <div class="nd-grid">
          {#each nodes as n (n.name)}
            {@const { games, other } = split(n)}
            <button
              type="button"
              class="nd-card"
              aria-pressed={selected?.name === n.name}
              onclick={() => (selectedName = selected?.name === n.name ? null : n.name)}
            >
              <div class="nd-card-head">
                <span class="nd-name">{n.name}</span>
                <Status tone={n.ready ? 'success' : 'danger'}>{n.ready ? 'Ready' : 'Not ready'}</Status>
              </div>
              <div class="nd-card-sub">
                {(n.roles.length ? n.roles : ['worker']).join(', ')}
                {#if hasBreakdown}· {games.length} {games.length === 1 ? 'server' : 'servers'} · {other.length} other pods{/if}
              </div>
              {@render meter(n, 'cpu')}
              {@render meter(n, 'mem')}
            </button>
          {/each}
        </div>
        {#if !hasBreakdown && connected}
          <p class="nd-note">
            Per-server breakdown needs permission to list pods; update the Halcyon Helm chart to get it.
          </p>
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
                {#if p.phase !== 'Running'}<Badge tone="amber">{p.phase}</Badge>{/if}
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
          <dt>Kubelet</dt>
          <dd class="is-mono">{selected.kubeletVersion || '–'}</dd>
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
  .nd-fit {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 8px;
    margin-bottom: var(--space-4);
    font-size: 14px;
    color: var(--ink-muted);
  }
  .nd-fit strong { color: var(--ink); font-variant-numeric: tabular-nums; font-weight: 600; }
  .nd-fit-sep { color: var(--ink-subtle); }
  .nd-legend { display: inline-flex; gap: 14px; margin-left: auto; font-size: 12px; }
  .nd-legend span { display: inline-flex; align-items: center; gap: 6px; }
  .nd-legend i { width: 10px; height: 10px; border-radius: 2px; display: inline-block; }
  .nd-legend i[data-kind='game'] { background: var(--accent); }
  .nd-legend i[data-kind='other'] { background: var(--ink-subtle); opacity: 0.55; }
  .nd-legend i[data-kind='used'] { width: 2px; height: 12px; background: var(--ink); }

  .nd-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
    gap: var(--space-4);
  }
  .nd-card {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px 18px;
    text-align: left;
    font: inherit;
    color: inherit;
    background: var(--bg-100);
    border: 1px solid var(--line);
    border-radius: var(--radius-lg, 10px);
    cursor: pointer;
    transition: border-color 120ms ease;
  }
  .nd-card:hover { border-color: var(--line-strong); }
  .nd-card[aria-pressed='true'] { border-color: var(--accent); }
  .nd-card:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .nd-card-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .nd-name { font-variant-numeric: tabular-nums; font-size: 15px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nd-card-sub { margin-top: -8px; font-size: 12px; color: var(--ink-subtle); }

  .nd-meter { display: flex; flex-direction: column; gap: 6px; }
  .nd-meter-head { display: flex; justify-content: space-between; align-items: baseline; gap: 8px; font-size: 13px; }
  .nd-meter-name { color: var(--ink-muted); }
  .nd-meter-val { color: var(--ink-muted); font-variant-numeric: tabular-nums; font-size: 13px; }
  .nd-meter-val strong { color: var(--ink); font-weight: 600; }
  .nd-bar {
    position: relative;
    display: flex;
    height: 10px;
    border-radius: 999px;
    background: var(--data-track, var(--bg-300));
    overflow: hidden;
  }
  .nd-seg { height: 100%; flex: none; box-shadow: inset -1px 0 0 var(--bg-100); }
  .nd-seg[data-kind='game'] { background: var(--accent); }
  .nd-bar[data-hot] .nd-seg[data-kind='game'] { background: var(--danger); }
  .nd-seg[data-kind='other'] { background: var(--ink-subtle); opacity: 0.55; }
  .nd-used { position: absolute; top: -2px; bottom: -2px; width: 2px; margin-left: -1px; background: var(--ink); }
  .nd-meter-sub { display: flex; justify-content: space-between; font-size: 13px; color: var(--ink-subtle); font-variant-numeric: tabular-nums; }

  .nd-note { margin-top: var(--space-3); font-size: 13px; color: var(--ink-subtle); }
  .nd-none { font-size: 13px; color: var(--ink-subtle); margin: 0; }
  .nd-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .nd-list li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 0;
    border-bottom: 1px solid var(--line);
    font-size: 13px;
  }
  .nd-li-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--ink); }
  a.nd-li-name:hover { color: var(--accent); }
  .nd-li-name.is-muted { color: var(--ink-muted); }
  .nd-li-name small { margin-left: 6px; color: var(--ink-subtle); font-size: 11px; }
  .nd-li-res { font-variant-numeric: tabular-nums; font-size: 13px; color: var(--ink-muted); white-space: nowrap; }
</style>
