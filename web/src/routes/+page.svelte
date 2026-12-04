<script lang="ts">
  import { goto } from '$app/navigation';
  import {
    Button,
    Callout,
    ConfirmDialog,
    EmptyState,
    Input,
    Inspector,
    PageHeader,
    Status,
    Table,
    pushToast,
    registerHotkey,
    type MetaItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { apiFetch } from '$lib/api/halcyon.js';
  import { statusTone, type Server } from '$lib/types/halcyon.js';

  type ServerRow = Server & Record<string, unknown>;

  let servers = $state<Server[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let filter = $state('');
  let selectedId = $state<string | null>(null);
  let busyId = $state<string | null>(null);
  let killTarget = $state<Server | null>(null);

  async function loadServers(): Promise<void> {
    loading = true;
    error = null;
    try {
      servers = await apiFetch<Server[]>('/api/v1/servers');
      if (!selectedId && servers[0]) {
        selectedId = servers[0].id;
      }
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
    if (!q) return servers;
    return servers.filter(
      (s) =>
        s.name.toLowerCase().includes(q) ||
        s.template_slug.toLowerCase().includes(q) ||
        (s.owner_name || '').toLowerCase().includes(q) ||
        (s.preferred_node || '').toLowerCase().includes(q)
    );
  });

  const selected = $derived(
    filtered.find((s) => s.id === selectedId) ?? filtered[0] ?? null
  );

  const runningCount = $derived(servers.filter((s) => s.status === 'running').length);

  const metaStrip = $derived<MetaItem[]>([
    { value: servers.length, label: 'servers' },
    {
      value: runningCount,
      label: 'running',
      tone: runningCount > 0 ? 'success' : undefined
    }
  ]);

  $effect(() => {
    const unsubs = [
      registerHotkey(
        'j',
        () => {
          const list = filtered;
          if (!list.length) return;
          const idx = list.findIndex((s) => s.id === selected?.id);
          selectedId = list[(idx + 1) % list.length]?.id ?? null;
        },
        { label: 'Next server', group: 'Navigation' }
      ),
      registerHotkey(
        'k',
        () => {
          const list = filtered;
          if (!list.length) return;
          const idx = list.findIndex((s) => s.id === selected?.id);
          selectedId = list[(idx - 1 + list.length) % list.length]?.id ?? null;
        },
        { label: 'Previous server', group: 'Navigation' }
      )
    ];
    return () => {
      for (const off of unsubs) off();
    };
  });

  function formatPorts(srv: Server): string {
    const pub = srv.ports.filter((p) => p.exposure !== 'internal');
    if (!pub.length) return 'internal';
    return pub.map((p) => `${p.port}/${p.protocol}`).join(', ');
  }

  function formatNode(srv: Server): string {
    if (srv.active_node) return srv.active_node;
    if (srv.preferred_node) return `${srv.preferred_node} (${srv.scheduling_mode})`;
    return 'auto';
  }

  async function sendPower(
    srv: Server,
    action: 'start' | 'stop' | 'restart' | 'kill'
  ): Promise<void> {
    busyId = srv.id;
    try {
      const res = await apiFetch<Server>(`/api/v1/servers/${srv.id}/power`, {
        method: 'POST',
        body: JSON.stringify({ action })
      });
      const idx = servers.findIndex((item) => item.id === srv.id);
      if (idx >= 0) {
        servers[idx] = res;
      }
      pushToast({ title: `${srv.name}: ${action}`, tone: 'info' });
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Power action failed';
      error = msg;
      pushToast({ title: 'Power action failed', description: msg, tone: 'danger' });
    } finally {
      busyId = null;
      killTarget = null;
    }
  }

  const columns: TableColumn<ServerRow>[] = [
    { key: 'name', label: 'Name', sortable: true, render: nameCell },
    { key: 'template_slug', label: 'Template', mono: true },
    { key: 'runtime', label: 'Runtime', mono: true },
    {
      key: 'owner',
      label: 'Owner',
      text: (r) => `${r.owner_name || r.owner_type} (${r.owner_type})`
    },
    { key: 'node', label: 'Node', mono: true, text: (r) => formatNode(r) },
    { key: 'ports', label: 'Ports', mono: true, text: (r) => formatPorts(r) },
    { key: 'status', label: 'State', render: statusCell }
  ];
</script>

{#snippet nameCell(r: ServerRow)}
  <span class="u-name">{r.name}</span>
{/snippet}

{#snippet statusCell(r: ServerRow)}
  <Status tone={statusTone(r.status)}>{r.status}</Status>
{/snippet}

<div style="display: flex; flex: 1; min-width: 0; min-height: 0">
  <div class="u-main-col">
    <PageHeader
      breadcrumbs={[{ label: 'Workloads' }]}
      title="Servers"
      description="Kubernetes game servers and virtual machines scoped to your Authentik user and group memberships."
      meta={metaStrip}
    >
      {#snippet actions()}
        <Button size="sm" icon="refresh" onclick={loadServers}>Refresh</Button>
        <Button size="sm" variant="primary" shortcut="g n" onclick={() => void goto('/servers/new')}>
          New server
        </Button>
      {/snippet}
    </PageHeader>

    <div class="u-main-body">
      <div class="u-toolbar">
        <Input
          bind:value={filter}
          icon="search"
          placeholder="Filter by name, template, owner, node..."
          hotkey="/"
        />
      </div>

      {#if error}
        <Callout tone="danger" word="Error">{error}</Callout>
      {/if}

      {#if !loading && filtered.length === 0}
        <EmptyState
          title="No servers found."
          description="Create a server from a built-in YAML template or import a Pterodactyl egg to deploy on Kubernetes."
          backdrop="contours"
        >
          {#snippet action()}
            <Button size="sm" variant="primary" onclick={() => void goto('/servers/new')}>
              New server
            </Button>
            <Button size="sm" onclick={() => void goto('/templates')}>Browse templates</Button>
          {/snippet}
        </EmptyState>
      {:else}
        <Table
          {columns}
          rows={filtered as ServerRow[]}
          selected={selected?.id ?? null}
          onrowclick={(row) => {
            selectedId = row.id;
          }}
        >
          {#snippet rowActions(row)}
            <Button
              size="sm"
              variant="ghost"
              icon="terminal"
              onclick={() => void goto(`/servers/${row.id}`)}
            >
              Open
            </Button>
          {/snippet}
        </Table>
      {/if}
    </div>
  </div>

  {#if selected}
    <Inspector
      title={selected.name}
      subtitle={`${selected.runtime} · ${selected.template_slug} · ${selected.k8s_namespace}`}
    >
      {#snippet status()}
        <Status tone={statusTone(selected.status)}>{selected.status}</Status>
      {/snippet}

      {#snippet actions()}
        <Button
          size="sm"
          icon="terminal"
          onclick={() => void goto(`/servers/${selected.id}`)}
        >
          Open
        </Button>
        {#if selected.status === 'stopped'}
          <Button
            size="sm"
            variant="primary"
            disabled={busyId === selected.id}
            onclick={() => void sendPower(selected, 'start')}
          >
            Start
          </Button>
        {:else}
          <Button
            size="sm"
            disabled={busyId === selected.id}
            onclick={() => void sendPower(selected, 'stop')}
          >
            Stop
          </Button>
        {/if}
        <Button
          size="sm"
          variant="ghost"
          disabled={busyId === selected.id}
          onclick={() => void sendPower(selected, 'restart')}
        >
          Restart
        </Button>
        {#if selected.status !== 'stopped'}
          <Button
            size="sm"
            variant="danger"
            disabled={busyId === selected.id}
            onclick={() => {
              killTarget = selected;
            }}
          >
            Kill
          </Button>
        {/if}
      {/snippet}

      <div class="u-section">
        <h2 class="u-section-title">Placement &amp; Storage</h2>
        <dl class="u-kv">
          <dt>Owner</dt>
          <dd>{selected.owner_name || selected.owner_type} ({selected.owner_type})</dd>
          <dt>Scheduling</dt>
          <dd class="is-mono">{selected.scheduling_mode}</dd>
          <dt>Preferred node</dt>
          <dd class="is-mono">{selected.preferred_node || 'auto'}</dd>
          <dt>Active node</dt>
          <dd class="is-mono">{selected.active_node || 'pending'}</dd>
          <dt>Storage</dt>
          <dd class="is-mono">{selected.storage_size_gi} GiB · {selected.storage_class}</dd>
          <dt>Limits</dt>
          <dd class="is-mono">
            {selected.resource_limits.cpu_limit} / {selected.resource_limits.memory_limit}
          </dd>
        </dl>
      </div>

      <div class="u-section">
        <h2 class="u-section-title">Ports</h2>
        <dl class="u-kv">
          {#each selected.ports as p (p.id)}
            <dt>{p.name} ({p.exposure})</dt>
            <dd class="is-mono">
              {p.external_ip ? `${p.external_ip}:` : ''}{p.external_port || p.port}/{p.protocol}
            </dd>
          {/each}
        </dl>
      </div>
    </Inspector>
  {/if}

  <ConfirmDialog
    open={Boolean(killTarget)}
    title={`Force kill ${killTarget?.name || 'server'}?`}
    description="Immediately terminates the StatefulSet pod without a graceful save."
    confirmLabel="Force kill"
    tone="danger"
    loading={Boolean(killTarget && busyId === killTarget.id)}
    onclose={() => {
      killTarget = null;
    }}
    onconfirm={() => {
      if (killTarget) void sendPower(killTarget, 'kill');
    }}
  />
</div>
