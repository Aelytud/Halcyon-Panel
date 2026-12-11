<script lang="ts">
  import { goto } from '$app/navigation';
  import {
    Badge,
    Button,
    Callout,
    ConfirmDialog,
    EmptyState,
    Input,
    KpiStrip,
    PageHeader,
    Panel,
    Segmented,
    ServerCard,
    Status,
    Table,
    pushToast,
    type KpiItem,
    type MetaItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { parseCpuMillicores, parseMemoryBytes } from '$lib/api/halcyon.js';
  import { session } from '$lib/state/session.svelte.js';
  import { statusTone, templateColor, templateIcon, type Server } from '$lib/types/halcyon.js';

  type ServerRow = Server & Record<string, unknown>;

  let servers = $state<Server[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let filter = $state('');
  let statusFilter = $state<'all' | 'running' | 'stopped'>('all');
  let viewMode = $state<'grid' | 'table'>('grid');
  let busyId = $state<string | null>(null);
  let killTarget = $state<Server | null>(null);

  const canCreate = $derived(session.can('server.create'));
  const canPower = $derived(session.can('server.power'));

  async function loadServers(): Promise<void> {
    loading = true;
    error = null;
    try {
      servers = await api.get<Server[]>('/servers');
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed to load servers';
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void loadServers();
  });

  const filtered = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    return servers.filter((s) => {
      if (statusFilter === 'running' && s.status !== 'running') return false;
      if (statusFilter === 'stopped' && s.status !== 'stopped') return false;
      if (!q) return true;
      return (
        s.name.toLowerCase().includes(q) ||
        s.templateSlug.toLowerCase().includes(q) ||
        (s.ownerName || '').toLowerCase().includes(q) ||
        (s.activeNode || s.preferredNode || '').toLowerCase().includes(q)
      );
    });
  });

  const runningCount = $derived(servers.filter((s) => s.status === 'running').length);
  const totalCpuCores = $derived(
    servers.reduce((acc, s) => acc + parseCpuMillicores(s.resourceLimits.cpuLimit), 0) / 1000
  );
  const totalMemGiB = $derived(
    servers.reduce((acc, s) => acc + parseMemoryBytes(s.resourceLimits.memoryLimit), 0) / 1024 ** 3
  );
  const totalStorageGi = $derived(servers.reduce((acc, s) => acc + s.storageSizeGi, 0));

  const fleetKpis = $derived<KpiItem[]>([
    {
      label: 'Total servers',
      value: servers.length,
      note: `${servers.filter((s) => s.runtime === 'k8s-pod').length} pods · ${servers.filter((s) => s.runtime !== 'k8s-pod').length} VMs`
    },
    {
      label: 'Online now',
      value: runningCount,
      note: servers.length ? `${Math.round((runningCount / servers.length) * 100)}% active` : 'No servers yet'
    },
    {
      label: 'Allocated compute',
      value: totalCpuCores.toFixed(1),
      unit: 'vCPU',
      note: `${totalMemGiB.toFixed(1)} GiB RAM limit`
    },
    {
      label: 'Persistent storage',
      value: totalStorageGi,
      unit: 'GiB',
      note: 'Across all PVCs'
    }
  ]);

  const metaStrip = $derived<MetaItem[]>([
    { value: servers.length, label: 'servers' },
    { value: runningCount, label: 'online', tone: runningCount > 0 ? 'success' : undefined }
  ]);

  function primaryAddress(srv: Server): string {
    const pub = srv.ports.find((p) => p.exposure !== 'internal') ?? srv.ports[0];
    if (!pub) return 'internal only';
    return pub.externalIp
      ? `${pub.externalIp}:${pub.externalPort || pub.port}`
      : `:${pub.externalPort || pub.port} (${pub.protocol})`;
  }

  function toCardPhase(
    status: Server['status']
  ): 'running' | 'starting' | 'stopping' | 'stopped' | 'degraded' | 'failed' | 'unknown' {
    return status;
  }

  async function sendPower(
    srv: Server,
    action: 'start' | 'stop' | 'restart' | 'kill'
  ): Promise<void> {
    busyId = srv.id;
    try {
      const res = await api.post<Server>(`/servers/${srv.id}/power`, { action });
      servers = servers.map((item) => (item.id === srv.id ? res : item));
      pushToast({ title: `${srv.name}: ${action}`, tone: action === 'stop' || action === 'kill' ? 'warning' : 'success' });
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Power action failed';
      pushToast({ title: 'Power action failed', description: msg, tone: 'danger' });
    } finally {
      busyId = null;
      killTarget = null;
    }
  }

  const columns: TableColumn<ServerRow>[] = [
    { key: 'name', label: 'Name', sortable: true, render: nameCell },
    { key: 'templateSlug', label: 'Template', render: templateCell },
    { key: 'runtime', label: 'Runtime', mono: true },
    { key: 'address', label: 'Address', mono: true, text: (r) => primaryAddress(r) },
    { key: 'node', label: 'Node', mono: true, text: (r) => r.activeNode || r.preferredNode || 'auto' },
    { key: 'status', label: 'State', render: statusCell }
  ];
</script>

{#snippet nameCell(r: ServerRow)}
  <span class="u-name">{r.name}</span>
{/snippet}

{#snippet templateCell(r: ServerRow)}
  <Badge tone={templateColor(r.templateSlug)}>{r.templateSlug}</Badge>
{/snippet}

{#snippet statusCell(r: ServerRow)}
  <Status tone={statusTone(r.status)}>{r.status}</Status>
{/snippet}

<div class="u-main-col">
  <PageHeader
    breadcrumbs={[{ label: 'Game Servers' }]}
    title="Servers"
    description="Manage Kubernetes game servers and VMs with live consoles, telemetry charts, files, backups, and schedules."
    meta={metaStrip}
  >
    {#snippet actions()}
      <Button size="sm" icon="refresh" onclick={loadServers}>Refresh</Button>
      {#if canCreate}
        <Button size="sm" variant="success" icon="plus" shortcut="g n" onclick={() => void goto('/servers/new')}>
          Deploy server
        </Button>
      {/if}
    {/snippet}
  </PageHeader>

  <div class="u-main-body" style="padding: 0 var(--space-6) var(--space-8); display: flex; flex-direction: column; gap: var(--space-4)">
    {#if servers.length > 0}
      <Panel flush>
        <KpiStrip items={fleetKpis} {loading} />
      </Panel>
    {/if}

    <div style="display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--space-3)">
      <div style="display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-3)">
        <Segmented
          value={statusFilter}
          items={[
            { value: 'all', label: 'All' },
            { value: 'running', label: 'Online' },
            { value: 'stopped', label: 'Stopped' }
          ]}
          onchange={(v) => (statusFilter = v === 'running' || v === 'stopped' ? v : 'all')}
        />
        <div style="width: 260px">
          <Input bind:value={filter} icon="search" placeholder="Search servers…" hotkey="/" />
        </div>
      </div>
      <Segmented
        value={viewMode}
        items={[
          { value: 'grid', label: 'Cards' },
          { value: 'table', label: 'Table' }
        ]}
        onchange={(v) => (viewMode = v === 'table' ? 'table' : 'grid')}
      />
    </div>

    {#if error}
      <Callout tone="danger" word="Error">{error}</Callout>
    {/if}

    {#if !loading && filtered.length === 0}
      <EmptyState
        title={filter ? 'No matching servers' : 'No game servers yet'}
        description={filter
          ? 'Try clearing your search or status filter.'
          : 'Deploy your first server from a built-in template or imported Pterodactyl egg.'}
      >
        {#snippet action()}
          {#if canCreate}
            <Button variant="success" icon="plus" onclick={() => void goto('/servers/new')}>
              Deploy server
            </Button>
          {/if}
        {/snippet}
      </EmptyState>
    {:else if viewMode === 'grid'}
      <div class="h-server-grid">
        {#each filtered as srv (srv.id)}
          <ServerCard
            name={srv.name}
            template={srv.templateSlug}
            category={srv.runtime}
            icon={templateIcon(srv.templateSlug, srv.runtime)}
            status={toCardPhase(srv.status)}
            address={primaryAddress(srv)}
            node={srv.activeNode || srv.preferredNode || 'auto'}
            resources={[
              { label: 'CPU', value: srv.resourceLimits.cpuLimit },
              { label: 'Memory', value: srv.resourceLimits.memoryLimit },
              { label: 'Disk', value: `${srv.storageSizeGi} GiB` }
            ]}
            href={`/servers/${srv.id}`}
            {canPower}
            busy={busyId === srv.id}
            onpower={(action) => void sendPower(srv, action)}
          />
        {/each}
      </div>
    {:else}
      <Table
        columns={columns}
        rows={filtered as ServerRow[]}
        rowKey={(r) => r.id}
        onrowclick={(row) => void goto(`/servers/${row.id}`)}
      />
    {/if}
  </div>

  <ConfirmDialog
    open={Boolean(killTarget)}
    title={`Force kill ${killTarget?.name || 'server'}?`}
    description="Terminates the running container immediately without a graceful save."
    confirmLabel="Kill server"
    tone="danger"
    onclose={() => (killTarget = null)}
    onconfirm={() => killTarget && void sendPower(killTarget, 'kill')}
  />
</div>
