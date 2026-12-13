<script lang="ts">
  import {
    Badge,
    Button,
    Callout,
    EmptyState,
    Inspector,
    KpiStrip,
    PageHeader,
    Panel,
    Status,
    Table,
    type KpiItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { parseCpuMillicores, parseMemoryBytes } from '$lib/api/halcyon.js';
  import type { ClusterNode, NodesResponse } from '$lib/types/halcyon.js';

  type NodeRow = ClusterNode & Record<string, unknown>;

  let nodes = $state<ClusterNode[]>([]);
  let connected = $state(false);
  let infoMessage = $state<string | null>(null);
  let selectedName = $state<string | null>(null);

  async function loadNodes(): Promise<void> {
    try {
      const res = await api.get<NodesResponse>('/nodes');
      connected = res.clusterConnected;
      infoMessage = res.message || null;
      nodes = res.nodes;
      if (!selectedName && res.nodes[0]) {
        selectedName = res.nodes[0].name;
      }
    } catch (err) {
      infoMessage = err instanceof Error ? err.message : 'Failed loading nodes';
    }
  }

  $effect(() => {
    void loadNodes();
  });

  const selected = $derived(
    nodes.find((n) => n.name === selectedName) ?? nodes[0] ?? null
  );

  const readyNodes = $derived(nodes.filter((n) => n.ready).length);
  const offlineNodes = $derived(nodes.length - readyNodes);
  const totalCpu = $derived(nodes.reduce((a, n) => a + parseCpuMillicores(n.cpuCapacity), 0) / 1000);
  const totalMemGiB = $derived(nodes.reduce((a, n) => a + parseMemoryBytes(n.memoryCapacity), 0) / 1024 ** 3);

  const clusterKpis = $derived<KpiItem[]>([
    { label: 'Ready nodes', value: `${readyNodes} / ${nodes.length}` },
    { label: 'Offline nodes', value: offlineNodes },
    { label: 'Total CPU capacity', value: totalCpu.toFixed(0), unit: 'cores' },
    { label: 'Total RAM capacity', value: totalMemGiB.toFixed(0), unit: 'GiB' }
  ]);

  const columns: TableColumn<NodeRow>[] = [
    { key: 'name', label: 'Node', mono: true, sortable: true, render: nameCell },
    { key: 'roles', label: 'Roles', render: rolesCell },
    { key: 'cpuCapacity', label: 'CPU', mono: true },
    { key: 'memoryCapacity', label: 'Memory', mono: true },
    {
      key: 'kubeletVersion',
      label: 'Kubelet',
      mono: true,
      muted: true,
      text: (r) => r.kubeletVersion || '–'
    },
    { key: 'ready', label: 'State', render: stateCell }
  ];
</script>

{#snippet nameCell(r: NodeRow)}
  <span class="u-name is-mono">{r.name}</span>
{/snippet}

{#snippet rolesCell(r: NodeRow)}
  <div style="display: flex; gap: 4px; flex-wrap: wrap">
    {#each r.roles.length ? r.roles : ['worker'] as role (role)}
      <Badge tone={role.includes('control') || role.includes('master') ? 'violet' : 'sky'}>{role}</Badge>
    {/each}
  </div>
{/snippet}

{#snippet stateCell(r: NodeRow)}
  <Status tone={r.ready ? 'success' : 'danger'}>
    {r.ready ? 'Ready' : 'NotReady'}
  </Status>
{/snippet}

<div style="display: flex; flex: 1; min-width: 0; min-height: 0">
  <div class="u-main-col">
    <PageHeader
      breadcrumbs={[{ label: 'Cluster' }]}
      title="Cluster nodes"
      description="Kubernetes worker nodes available for preferred or pinned server placement."
      meta={[
        { value: nodes.length, label: 'nodes' },
        {
          value: connected ? 'connected' : 'offline',
          tone: connected ? 'success' : 'warning'
        }
      ]}
    >
      {#snippet actions()}
        <Button size="sm" icon="refresh" onclick={loadNodes}>Refresh</Button>
      {/snippet}
    </PageHeader>

    <div class="u-main-body">
      {#if nodes.length > 0}
        <Panel flush>
          <KpiStrip items={clusterKpis} />
        </Panel>
      {/if}

      {#if infoMessage}
        <Callout tone="warning" word="Cluster">{infoMessage}</Callout>
      {/if}

      {#if nodes.length === 0}
        <EmptyState
          title="No Kubernetes nodes visible."
          description="Run Halcyon inside your cluster or provide a valid kubeconfig to inspect node capacity and select preferred nodes."
          backdrop="contours"
        />
      {:else}
        <Table
          {columns}
          rows={nodes as NodeRow[]}
          rowKey={(r) => r.name}
          selected={selected?.name ?? null}
          onrowclick={(row) => {
            selectedName = row.name;
          }}
        />
      {/if}
    </div>
  </div>

  {#if selected}
    <Inspector title={selected.name} subtitle={selected.osImage || 'Kubernetes node'}>
      {#snippet status()}
        <Status tone={selected.ready ? 'success' : 'danger'}>
          {selected.ready ? 'Ready' : 'NotReady'}
        </Status>
      {/snippet}

      <div class="u-section">
        <h2 class="u-section-title">Node Labels</h2>
        <dl class="u-kv">
          {#each Object.entries(selected.labels) as [key, val] (key)}
            <dt class="is-mono">{key}</dt>
            <dd class="is-mono">{val}</dd>
          {/each}
        </dl>
      </div>
    </Inspector>
  {/if}
</div>
