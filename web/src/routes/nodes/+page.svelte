<script lang="ts">
  import {
    Button,
    Callout,
    EmptyState,
    Inspector,
    PageHeader,
    Status,
    Table,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { formatCores as cores, formatMemory as memory, type ClusterNode, type NodesResponse } from '$lib/types/halcyon.js';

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



  const columns: TableColumn<NodeRow>[] = [
    { key: 'name', label: 'Node', mono: true, sortable: true, render: nameCell },
    { key: 'roles', label: 'Roles', render: rolesCell },
    { key: 'cpuCapacity', label: 'CPU', mono: true, text: (r) => cores(r.cpuCapacity) },
    { key: 'memoryCapacity', label: 'Memory', mono: true, text: (r) => memory(r.memoryCapacity) },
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
  <span class="nd-roles">{(r.roles.length ? r.roles : ['worker']).join(', ')}</span>
{/snippet}

{#snippet stateCell(r: NodeRow)}
  <Status tone={r.ready ? 'success' : 'danger'}>
    {r.ready ? 'Ready' : 'Not ready'}
  </Status>
{/snippet}

<div style="display: flex; flex: 1; min-width: 0; min-height: 0">
  <div class="u-main-col">
    <PageHeader
      breadcrumbs={[{ label: 'Cluster' }]}
      title="Cluster nodes"
      description="Kubernetes worker nodes available for preferred or pinned server placement."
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

<style>
  .nd-roles { font-family: var(--font-mono); font-size: 13px; color: var(--ink-muted); }
</style>
