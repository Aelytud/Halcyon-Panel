<script lang="ts">
  import {
    Button,
    Callout,
    EmptyState,
    Inspector,
    PageHeader,
    Status
  } from '@aelytud/kronos-ui';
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

  /*
   * Block grid: each block is a fixed share of the node (a quarter core, one GiB, ...), picked so
   * a node shows 24 to 64 blocks. Blocks are filled in order: game servers (each its own run),
   * then system and other pods, then free room.
   */
  interface Cell {
    kind: 'game' | 'other' | 'free';
    label: string;
  }
  const CPU_UNITS = [100, 250, 500, 1000, 2000, 4000];
  const MEM_UNITS = [256, 512, 1024, 2048, 4096, 8192].map((m) => m * 1024 ** 2);
  function unitFor(total: number, units: number[]): number {
    return units.find((u) => total / u <= 64) ?? units[units.length - 1]!;
  }
  function cells(n: ClusterNode, res: 'cpu' | 'mem'): { cells: Cell[]; unit: number } {
    const t = totals(n, res);
    const unit = unitFor(t.total, res === 'cpu' ? CPU_UNITS : MEM_UNITS);
    const count = Math.max(1, Math.round(t.total / unit));
    const out: Cell[] = [];
    let carry = 0;
    for (const sg of segments(n, res)) {
      carry += sg.value / unit;
      const k = Math.round(carry) - out.length;
      for (let i = 0; i < k && out.length < count; i++) out.push({ kind: sg.kind, label: `${sg.label}: ${t.fmt(sg.value)}` });
    }
    while (out.length < count) out.push({ kind: 'free', label: 'Free' });
    return { cells: out, unit };
  }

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

{#snippet blocks(n: ClusterNode, res: 'cpu' | 'mem')}
  {@const t = totals(n, res)}
  {@const g = cells(n, res)}
  <div class="nd-res" data-full={n.ready && t.pct >= 90 ? 'true' : undefined}>
    <div class="nd-res-head">
      <span>{res === 'cpu' ? 'CPU' : 'Memory'}</span>
      <span class="nd-res-num"><strong>{t.fmt(t.free)}</strong> free of {t.fmt(t.total)}</span>
    </div>
    <div class="nd-cells" style:--cols={Math.min(32, g.cells.length)} role="img" aria-label="{res === 'cpu' ? 'CPU' : 'Memory'}: {t.fmt(t.reserved)} of {t.fmt(t.total)} reserved">
      {#each g.cells as c, i (i)}
        <span class="nd-cell" data-kind={c.kind} title={c.label} style:--d="{i * 8}ms"></span>
      {/each}
    </div>
    {#if t.used != null}
      <span class="nd-now">In use right now: {t.fmt(t.used)}{#if t.usedPct != null} ({Math.round(t.usedPct)} %){/if}</span>
    {/if}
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
        <div class="nd-top">
          <p class="nd-fit">
            The largest new server that fits right now has <strong>{coresOf(bestFit.cpu)}</strong> and <strong>{bytesOf(bestFit.mem)}</strong>.
          </p>
          {#if hasBreakdown}
            <p class="nd-legend">
              <span><i data-kind="game"></i>Game servers</span>
              <span><i data-kind="other"></i>System and other apps</span>
              <span><i data-kind="free"></i>Free</span>
            </p>
          {/if}
        </div>

        <ul class="nd-grid">
          {#each nodes as n (n.name)}
            {@const { games } = split(n)}
            <li>
              <button
                type="button"
                class="nd-card"
                class:is-down={!n.ready}
                class:is-on={selected?.name === n.name}
                aria-pressed={selected?.name === n.name}
                onclick={() => (selectedName = selected?.name === n.name ? null : n.name)}
              >
                <span class="nd-card-head">
                  <span class="nd-dot" data-ok={n.ready ? 'true' : 'false'}></span>
                  <strong>{n.name}</strong>
                  <span class="nd-card-sub">{n.ready ? `${games.length} ${games.length === 1 ? 'server' : 'servers'}` : 'Not ready'}{n.internalIp ? ` · ${n.internalIp}` : ''}</span>
                </span>
                {#if n.ready}
                  {@render blocks(n, 'cpu')}
                  {@render blocks(n, 'mem')}
                {:else}
                  <span class="nd-off">Nothing can start here until the node is back.</span>
                {/if}
              </button>
            </li>
          {/each}
        </ul>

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
  .nd-top { display: flex; flex-wrap: wrap; align-items: baseline; justify-content: space-between; gap: 8px 24px; margin-bottom: var(--space-4); }
  .nd-fit { margin: 0; font-size: 14px; color: var(--ink-muted); }
  .nd-fit strong { color: var(--ink); font-weight: 600; font-variant-numeric: tabular-nums; }

  .nd-grid { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(min(380px, 100%), 1fr)); gap: var(--space-4); }
  .nd-card { display: flex; flex-direction: column; gap: 18px; width: 100%; padding: 18px 20px 20px; border: 0; border-radius: var(--radius-lg); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); color: inherit; font: inherit; text-align: left; cursor: pointer; transition: box-shadow 140ms ease, background-color 140ms ease; }
  .nd-card:hover { box-shadow: inset 0 0 0 1px var(--ink-subtle); }
  .nd-card.is-on { background: var(--bg-200); box-shadow: inset 0 0 0 1px var(--ink-muted); }
  .nd-card:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .nd-card-head { display: grid; grid-template-columns: auto 1fr; align-items: center; column-gap: 10px; }
  .nd-card-head strong { font-size: 15px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nd-card-sub { grid-column: 2; font-size: 13px; color: var(--ink-muted); }
  .nd-card.is-down strong { color: var(--ink-muted); }
  .nd-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--success); flex: none; }
  .nd-dot[data-ok='false'] { background: var(--danger); }
  .nd-off { font-size: 13px; color: var(--ink-muted); }
  .nd-bad { color: var(--danger); }

  .nd-res { display: flex; flex-direction: column; gap: 8px; min-width: 0; }
  .nd-res-head { display: flex; justify-content: space-between; gap: 12px; font-size: 13px; color: var(--ink-muted); }
  .nd-res-num { font-variant-numeric: tabular-nums; }
  .nd-res-num strong { color: var(--ink); font-weight: 600; }
  .nd-res[data-full] .nd-res-num strong { color: var(--warning); }
  .nd-cells { display: grid; grid-template-columns: repeat(var(--cols), 1fr); gap: 4px; max-width: calc(var(--cols) * 22px); }
  .nd-cell { aspect-ratio: 1; border-radius: 3px; background: var(--bg-300); animation: nd-pop 360ms cubic-bezier(0.2, 0.8, 0.2, 1) both; animation-delay: var(--d); }
  .nd-cell[data-kind='game'] { background: var(--accent); }
  .nd-cell[data-kind='other'] { background: var(--ink-subtle); opacity: 0.7; }
  .nd-cell[data-kind='free'] { background: transparent; box-shadow: inset 0 0 0 1px var(--line-strong); }
  @keyframes nd-pop { from { opacity: 0; transform: scale(0.6); } }
  @media (prefers-reduced-motion: reduce) { .nd-cell { animation: none; } }
  .nd-now { font-size: 12px; color: var(--ink-subtle); font-variant-numeric: tabular-nums; }

  .nd-legend { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 16px; margin: 0; font-size: 13px; color: var(--ink-muted); }
  .nd-legend span { display: inline-flex; align-items: center; gap: 6px; }
  .nd-legend i { width: 9px; height: 9px; border-radius: 2px; }
  .nd-legend i[data-kind='game'] { background: var(--accent); }
  .nd-legend i[data-kind='other'] { background: var(--ink-subtle); opacity: 0.7; }
  .nd-legend i[data-kind='free'] { box-shadow: inset 0 0 0 1px var(--line-strong); }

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
