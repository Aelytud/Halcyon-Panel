<script lang="ts">
  import { pollVisible } from '$lib/poll.js';
  import {
    RefreshButton,
    Callout,
    ClusterNodes,
    errorMessage,
    type ClusterNode as KronosClusterNode,
    type ClusterResourceSummary
  } from '@aelytud/kronos-ui';
  import { isAdmin, refreshNodes, syncServerAlerts } from '$lib/state/session.svelte.js';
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
  /** The list itself did not come, as opposed to a cluster that is away. */
  let failed = $state<string | null>(null);
  let selectedId = $state<string | null>(null);

  async function loadNodes(): Promise<boolean> {
    try {
      const [res, list] = await Promise.all([
        refreshNodes(),
        api.get<Server[]>('/servers').catch(() => null)
      ]);
      connected = res.clusterConnected;
      infoMessage = res.message || null;
      failed = null;
      nodes = res.nodes;
      if (list) {
        servers = list;
        syncServerAlerts(list);
      }
      return true;
    } catch (err) {
      failed = errorMessage(err);
      return false;
    } finally {
      loaded = true;
    }
  }

  $effect(() => pollVisible(async () => void (await loadNodes()), 15_000));

  const byId = $derived(new Map(servers.map((s) => [s.id, s])));

  function split(n: ClusterNode): { games: NodeWorkload[]; other: NodeWorkload[] } {
    const w = n.workloads ?? [];
    return { games: w.filter((p) => p.serverId), other: w.filter((p) => !p.serverId) };
  }

  function serverLabel(p: NodeWorkload): string {
    const s = p.serverId ? byId.get(p.serverId) : undefined;
    return s?.name ?? p.serverSlug ?? p.name;
  }

  function nodeServers(n: ClusterNode): {
    running: number;
    total: number;
    runningPods: NodeWorkload[];
    stoppedServers: Server[];
  } {
    const runningPods = split(n).games;
    const runningIds = new Set<string>();
    for (const p of runningPods) {
      if (p.serverId) runningIds.add(p.serverId);
    }
    for (const s of servers) {
      if (
        s.activeNode === n.name &&
        (s.status === 'running' || s.status === 'starting' || s.status === 'degraded')
      ) {
        runningIds.add(s.id);
      }
    }
    const allOnNode = servers.filter(
      (s) =>
        runningIds.has(s.id) ||
        s.activeNode === n.name ||
        (!s.activeNode && s.preferredNode === n.name)
    );
    const stoppedServers = allOnNode
      .filter((s) => !runningIds.has(s.id))
      .sort((a, b) => a.name.localeCompare(b.name));
    return {
      running: runningIds.size,
      total: Math.max(allOnNode.length, runningIds.size),
      runningPods,
      stoppedServers
    };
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
      fmt
    };
  }

  const PRESSURE: Record<string, string> = {
    MemoryPressure: 'Memory',
    DiskPressure: 'Disk',
    PIDPressure: 'Processes',
    NetworkUnavailable: 'Network'
  };

  function flags(n: ClusterNode): string[] {
    const out: string[] = [];
    for (const c of n.conditions ?? []) {
      if (c.kind in PRESSURE && c.status === 'True') out.push(`${PRESSURE[c.kind]} pressure`);
    }
    if ((n.taints ?? []).some((t) => t.endsWith(':NoSchedule') && !t.startsWith('node-role'))) {
      out.push('No new pods');
    }
    return out;
  }

  function since(iso?: string | null): string {
    if (!iso) return '';
    const s = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000);
    const u: [number, string][] = [
      [86400, 'day'],
      [3600, 'hour'],
      [60, 'minute']
    ];
    for (const [sec, w] of u) {
      if (s >= sec) {
        const v = Math.floor(s / sec);
        return `${v} ${w}${v === 1 ? '' : 's'}`;
      }
    }
    return 'a moment';
  }

  const hasBreakdown = $derived(nodes.some((n) => (n.workloads?.length ?? 0) > 0));

  const resources = $derived.by<ClusterResourceSummary[]>(() => {
    const up = nodes.filter((n) => n.ready);
    const sum = (res: 'cpu' | 'mem', k: 'total' | 'reserved' | 'used') =>
      up.reduce((acc, n) => acc + (totals(n, res)[k] ?? 0), 0);
    function resource(key: 'cpu' | 'mem', label: string, fmt: (value: number) => string): ClusterResourceSummary {
      const total = sum(key, 'total');
      const complete = up.length > 0 && up.every((n) => totals(n, key).total > 0);
      const reserved =
        complete && up.every((n) => (key === 'cpu' ? n.cpuRequestedMilli : n.memoryRequestedBytes) != null);
      const measured = complete && up.every((n) => totals(n, key).used !== null);
      return {
        label,
        total,
        value: reserved ? sum(key, 'reserved') : null,
        caption: reserved
          ? `${fmt(sum(key, 'reserved'))} of ${fmt(total)} reserved`
          : 'Reservations unavailable',
        detail: measured ? `${fmt(sum(key, 'used'))} in use` : 'Usage unavailable'
      };
    }
    const pods = up.every((n) => n.workloads != null)
      ? up.reduce((count, n) => count + (n.workloads?.length ?? 0), 0)
      : null;
    const slots = up.every((n) => n.podsAllocatable)
      ? up.reduce((count, n) => count + (n.podsAllocatable ?? 0), 0)
      : 0;
    const figures = [resource('cpu', 'CPU', coresOf), resource('mem', 'Memory', bytesOf)];
    // Others only get their own servers, so the pods they see are not all there are.
    if (!isAdmin()) return figures;
    return [
      ...figures,
      {
        label: 'Pods',
        total: slots,
        value: pods,
        caption:
          pods == null || !up.length
            ? 'Pod count unavailable'
            : slots
              ? `${pods} of ${slots} scheduled`
              : `${pods} scheduled`,
        detail:
          pods != null && up.length
            ? `${up.reduce((count, n) => count + split(n).games.length, 0)} game server pods`
            : undefined
      }
    ];
  });

  const mappedNodes = $derived.by<KronosClusterNode[]>(() =>
    nodes.map((n) => {
      const c = totals(n, 'cpu');
      const m = totals(n, 'mem');
      const { games, other } = split(n);
      const gameCpu = games.reduce((a, p) => a + p.cpuRequestMilli, 0);
      const gameMem = games.reduce((a, p) => a + p.memoryRequestBytes, 0);
      const ns = nodeServers(n);
      const podCount = n.workloads?.length ?? 0;
      const bigOther = other.filter((p) => p.cpuRequestMilli > 0 || p.memoryRequestBytes > 0).slice(0, 8);
      const problems = (n.conditions ?? []).filter((x) => x.kind !== 'Ready' && x.status === 'True');

      return {
        id: n.name,
        name: n.name,
        ready: n.ready,
        subtitle: [(n.roles.length ? n.roles : ['worker']).join(', '), n.internalIp].filter(Boolean).join(' · '),
        cpu: {
          total: c.total,
          reserved: c.reserved,
          primary: gameCpu,
          used: c.used,
          freeText: coresOf(c.free),
          totalText: coresOf(c.total),
          pct: c.pct
        },
        memory: {
          total: m.total,
          reserved: m.reserved,
          primary: gameMem,
          used: m.used,
          freeText: bytesOf(m.free),
          totalText: bytesOf(m.total),
          pct: m.pct
        },
        pods: isAdmin() ? { used: n.workloads ? podCount : null, total: n.podsAllocatable ?? null } : undefined,
        workloadsCount: { running: ns.running, total: ns.total },
        uptime: n.readySince ? since(n.readySince) : undefined,
        warnings: flags(n),
        offlineMessage: 'Not ready. Nothing can start here until the node is back.',
        roomRows: [
          { label: 'CPU', reserved: coresOf(c.reserved), free: coresOf(c.free), used: c.used != null ? coresOf(c.used) : undefined },
          { label: 'Memory', reserved: bytesOf(m.reserved), free: bytesOf(m.free), used: m.used != null ? bytesOf(m.used) : undefined },
          ...(isAdmin() && n.podsAllocatable
            ? [{ label: 'Pods', reserved: String(podCount), free: String(Math.max(0, n.podsAllocatable - podCount)) }]
            : [])
        ],
        roomNote: 'Reserved decides whether a new server fits; in use is what the node really does right now.',
        health: [
          { label: n.ready ? `Ready for ${since(n.readySince)}` : 'Not ready', ok: n.ready },
          ...Object.entries(PRESSURE).flatMap(([kind, word]) => {
            const cond = (n.conditions ?? []).find((x) => x.kind === kind);
            return cond ? [{ label: word, ok: cond.status !== 'True', detail: cond.status === 'True' ? cond.message || 'under pressure' : 'fine' }] : [];
          })
        ],
        healthNote: problems.length === 0 && n.ready ? 'No pressure on memory, disk or processes.' : undefined,
        primaryWorkloads: [
          ...ns.runningPods.map((p) => ({
            id: p.namespace + '/' + p.name,
            name: serverLabel(p),
            href: p.serverId ? `/servers/${p.serverId}` : undefined,
            meta: `${p.phase !== 'Running' ? p.phase : p.startedAt ? `up ${since(p.startedAt)}` : 'running'}${p.restarts ? ` · ${p.restarts} ${p.restarts === 1 ? 'restart' : 'restarts'}` : ''}`,
            bad: p.phase !== 'Running',
            resourcesText: `${coresOf(p.cpuRequestMilli)} · ${bytesOf(p.memoryRequestBytes)}`
          })),
          ...ns.stoppedServers.map((s) => ({
            id: 'stopped-' + s.id,
            name: s.name,
            href: `/servers/${s.id}`,
            meta: 'Stopped',
            muted: true,
            resourcesText: `${formatCores(s.resourceLimits.cpuLimit)} · ${formatMemory(s.resourceLimits.memoryLimit)}`
          }))
        ],
        primaryEmptyText: isAdmin() ? 'No Halcyon servers are placed or running on this node.' : 'None of your servers is on this node.',
        otherWorkloads: bigOther.map((p) => ({
          id: p.namespace + '/' + p.name,
          name: p.name,
          namespace: p.namespace,
          resourcesText: `${coresOf(p.cpuRequestMilli)} · ${bytesOf(p.memoryRequestBytes)}`
        })),
        otherOverflowText:
          other.length > bigOther.length
            ? `${other.length - bigOther.length} more, smaller or without reservations.`
            : undefined,
        system: !isAdmin() ? [] : [
          { label: 'Capacity', value: `${formatCores(n.cpuCapacity)} · ${formatMemory(n.memoryCapacity)}` },
          ...(n.ephemeralStorageCapacityBytes
            ? [{ label: 'Local disk', value: `${bytesOf(n.ephemeralStorageAllocatableBytes ?? n.ephemeralStorageCapacityBytes)} usable of ${bytesOf(n.ephemeralStorageCapacityBytes)}` }]
            : []),
          ...(n.osImage ? [{ label: 'System', value: n.osImage }] : []),
          ...(n.kernelVersion ? [{ label: 'Kernel', value: n.kernelVersion, mono: true }] : []),
          ...(n.containerRuntime ? [{ label: 'Runtime', value: n.containerRuntime, mono: true }] : []),
          { label: 'Kubelet', value: n.kubeletVersion || 'unknown', mono: true },
          ...(n.createdAt ? [{ label: 'Joined', value: `${since(n.createdAt)} ago` }] : [])
        ],
        taints: n.taints ?? [],
        labels: Object.entries(n.labels).map(([key, val]) => ({ label: key, value: val, mono: true }))
      };
    })
  );
</script>

<ClusterNodes
  nodes={mappedNodes}
  {resources}
  bind:selectedId
  widthKey="halcyon-nodes"
  title="Nodes"
  description="Reservations and live usage across ready nodes"
  breadcrumbs={[{ label: 'Infrastructure' }]}
  meta={connected || !loaded || failed ? [] : [{ value: 'Cluster not reachable', tone: 'warning' }]}
  loading={!loaded}
  primaryLabel={hasBreakdown ? (isAdmin() ? 'Game servers' : 'Your servers') : undefined}
  otherLabel={hasBreakdown ? 'Everything else' : undefined}
  liveLabel={hasBreakdown ? 'In use now' : undefined}
  workloadsColumnLabel={isAdmin() ? 'Servers' : 'Your servers'}
  primaryWorkloadsTitle={isAdmin() ? 'Game servers here' : 'Your servers here'}
  emptyTitle={failed ? 'The nodes could not be loaded' : connected ? 'No nodes to see' : 'The cluster does not answer'}
  emptyDescription={failed ?? (connected ? 'Halcyon needs permission to list nodes.' : 'Run Halcyon inside the cluster, or give it a kubeconfig. It keeps trying.')}
>
  {#snippet actions()}
    <RefreshButton size="sm" variant="ghost" onrefresh={() => loadNodes()} />
  {/snippet}

  {#snippet before()}
    {#if failed && nodes.length}
      <Callout tone="danger" word="No connection">{failed} The figures are the last known ones.</Callout>
    {:else if infoMessage}
      <Callout tone="warning" word="Cluster">{infoMessage}</Callout>
    {/if}
  {/snippet}

  {#snippet after()}
    {#if isAdmin() && !hasBreakdown && connected}
      <p class="u-muted u-type-small">
        Which server reserves what needs permission to list pods. Update the Halcyon Helm chart to get it.
      </p>
    {/if}
  {/snippet}
</ClusterNodes>
