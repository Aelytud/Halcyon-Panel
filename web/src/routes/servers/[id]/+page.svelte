<script lang="ts">
  import { tick } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Button,
    Callout,
    ConfirmDialog,
    EmptyState,
    Input,
    PageHeader,
    Select,
    Status,
    Table,
    pushToast,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { apiFetch, consoleWsUrl } from '$lib/api/halcyon.js';
  import {
    statusTone,
    type ClusterNode,
    type FileEntry,
    type NodesResponse,
    type Server
  } from '$lib/types/halcyon.js';

  type FileRow = FileEntry & Record<string, unknown>;

  const serverId = $derived(String(page.params.id ?? ''));

  let server = $state<Server | null>(null);
  let nodes = $state<ClusterNode[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let activeTab = $state('console');

  let confirmDeleteOpen = $state(false);
  let confirmKillOpen = $state(false);
  let deletingServer = $state(false);
  let deleteFileTarget = $state<FileEntry | null>(null);

  let logLines = $state<string[]>([]);
  let commandInput = $state('');
  let wsConnected = $state(false);
  let socket: WebSocket | null = null;
  let consoleEl = $state<HTMLElement | null>(null);

  let currentPath = $state('');
  let files = $state<FileEntry[]>([]);
  let editingFilePath = $state<string | null>(null);
  let editingContent = $state('');
  let fileMessage = $state<string | null>(null);

  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let envVars = $state<Record<string, string>>({});
  let renderedYaml = $state('');
  let savingConfig = $state(false);

  const nodeOptions = $derived([
    { value: '', label: 'Auto (cluster scheduler)' },
    ...nodes.map((n) => ({ value: n.name, label: n.name }))
  ]);

  const schedulingOptions = [
    { value: 'preferred', label: 'Preferred (soft)' },
    { value: 'pinned', label: 'Pinned (required)' }
  ];

  async function loadServer(): Promise<void> {
    loading = true;
    error = null;
    try {
      const res = await apiFetch<Server>(`/api/v1/servers/${serverId}`);
      server = res;
      preferredNode = res.preferred_node || '';
      schedulingMode = res.scheduling_mode;
      envVars = { ...res.env_vars };
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed to load server';
    } finally {
      loading = false;
    }
  }

  function connectConsole(): void {
    if (typeof window === 'undefined' || !serverId) return;
    if (socket) socket.close();
    const ws = new WebSocket(consoleWsUrl(serverId));
    ws.onopen = () => {
      wsConnected = true;
    };
    ws.onclose = () => {
      wsConnected = false;
    };
    ws.onmessage = (ev) => {
      const next = [...logLines, String(ev.data)];
      logLines = next.length > 500 ? next.slice(next.length - 500) : next;
      void tick().then(() => {
        if (consoleEl) {
          consoleEl.scrollTop = consoleEl.scrollHeight;
        }
      });
    };
    socket = ws;
  }

  function sendConsoleCommand(ev: Event): void {
    ev.preventDefault();
    const cmd = commandInput.trim();
    if (!cmd || !socket || socket.readyState !== WebSocket.OPEN) return;
    socket.send(cmd);
    logLines = [...logLines, `> ${cmd}`];
    commandInput = '';
  }

  async function sendPower(action: 'start' | 'stop' | 'restart' | 'kill'): Promise<void> {
    try {
      const res = await apiFetch<Server>(`/api/v1/servers/${serverId}/power`, {
        method: 'POST',
        body: JSON.stringify({ action })
      });
      server = res;
      confirmKillOpen = false;
      pushToast({ title: `Power: ${action}`, tone: 'info' });
      if (action === 'start' || action === 'restart') {
        setTimeout(connectConsole, 1000);
      }
    } catch (err) {
      error = err instanceof Error ? err.message : 'Power action failed';
    }
  }

  async function deleteServer(): Promise<void> {
    deletingServer = true;
    try {
      await apiFetch(`/api/v1/servers/${serverId}`, { method: 'DELETE' });
      confirmDeleteOpen = false;
      pushToast({ title: 'Server deleted', tone: 'info' });
      await goto('/');
    } catch (err) {
      error = err instanceof Error ? err.message : 'Delete failed';
    } finally {
      deletingServer = false;
    }
  }

  async function loadFiles(path = currentPath): Promise<void> {
    fileMessage = null;
    try {
      const res = await apiFetch<{ path: string; entries: FileEntry[] }>(
        `/api/v1/servers/${serverId}/files?path=${encodeURIComponent(path)}`
      );
      currentPath = res.path;
      files = res.entries;
    } catch (err) {
      fileMessage = err instanceof Error ? err.message : 'Failed to list files';
    }
  }

  async function openEntry(entry: FileEntry): Promise<void> {
    if (entry.is_dir) {
      await loadFiles(entry.path);
      return;
    }
    try {
      const res = await apiFetch<{ path: string; content: string }>(
        `/api/v1/servers/${serverId}/files?path=${encodeURIComponent(entry.path)}&raw=true`
      );
      editingFilePath = res.path;
      editingContent = res.content;
    } catch (err) {
      fileMessage = err instanceof Error ? err.message : 'Failed to read file';
    }
  }

  async function saveFile(): Promise<void> {
    if (!editingFilePath) return;
    try {
      await apiFetch(`/api/v1/servers/${serverId}/files`, {
        method: 'PUT',
        body: JSON.stringify({
          path: editingFilePath,
          content: editingContent
        })
      });
      fileMessage = `Saved ${editingFilePath}`;
      pushToast({ title: 'File saved', description: editingFilePath, tone: 'success' });
    } catch (err) {
      fileMessage = err instanceof Error ? err.message : 'Failed to save file';
    }
  }

  async function confirmDeleteFile(): Promise<void> {
    if (!deleteFileTarget) return;
    const path = deleteFileTarget.path;
    try {
      await apiFetch(`/api/v1/servers/${serverId}/files?path=${encodeURIComponent(path)}`, {
        method: 'DELETE'
      });
      deleteFileTarget = null;
      await loadFiles(currentPath);
      pushToast({ title: `Deleted ${path}`, tone: 'info' });
    } catch (err) {
      fileMessage = err instanceof Error ? err.message : 'Failed to delete file';
      deleteFileTarget = null;
    }
  }

  async function loadYaml(): Promise<void> {
    try {
      const res = await apiFetch<{ yaml: string }>(`/api/v1/servers/${serverId}/yaml`);
      renderedYaml = res.yaml;
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed loading YAML';
    }
  }

  async function saveConfig(ev: Event): Promise<void> {
    ev.preventDefault();
    savingConfig = true;
    try {
      const res = await apiFetch<Server>(`/api/v1/servers/${serverId}`, {
        method: 'PATCH',
        body: JSON.stringify({
          preferred_node: preferredNode,
          scheduling_mode: schedulingMode,
          env_vars: envVars
        })
      });
      server = res;
      await loadYaml();
      pushToast({ title: 'Configuration saved', tone: 'success' });
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed updating config';
    } finally {
      savingConfig = false;
    }
  }

  $effect(() => {
    if (activeTab === 'files') void loadFiles('');
    if (activeTab === 'configuration') void loadYaml();
  });

  $effect(() => {
    void serverId;
    void loadServer();
    connectConsole();
    void apiFetch<NodesResponse>('/api/v1/nodes')
      .then((nres) => {
        nodes = nres.nodes;
      })
      .catch(() => {
        // ignore offline nodes
      });

    return () => {
      socket?.close();
      socket = null;
    };
  });

  const fileColumns: TableColumn<FileRow>[] = [
    { key: 'name', label: 'Name', mono: true },
    { key: 'type', label: 'Type', muted: true, text: (r) => (r.is_dir ? 'dir' : 'file') },
    {
      key: 'size',
      label: 'Size',
      num: true,
      mono: true,
      text: (r) => (r.is_dir ? '–' : r.size)
    },
    { key: 'modified', label: 'Modified', mono: true, muted: true, text: (r) => r.modified || '–' }
  ];
</script>

<div class="u-main-col">
  <PageHeader
    title={server?.name || 'Server'}
    description={server ? `${server.runtime} · ${server.template_slug} · ${server.k8s_namespace}` : undefined}
    breadcrumbs={[{ label: 'Servers', href: '/' }, { label: server?.name || serverId }]}
    tabs={[
      { value: 'console', label: 'Console' },
      { value: 'files', label: 'Files' },
      { value: 'configuration', label: 'Configuration' },
      { value: 'network', label: 'Network' }
    ]}
    {activeTab}
    ontabchange={(tab) => {
      activeTab = tab;
    }}
  >
    {#snippet actions()}
      {#if server}
        <Status tone={statusTone(server.status)}>{server.status}</Status>
      {/if}
      <Button size="sm" onclick={() => void sendPower('start')}>Start</Button>
      <Button size="sm" onclick={() => void sendPower('stop')}>Stop</Button>
      <Button size="sm" onclick={() => void sendPower('restart')}>Restart</Button>
      <Button size="sm" variant="danger" onclick={() => (confirmKillOpen = true)}>Kill</Button>
      <Button size="sm" variant="danger" onclick={() => (confirmDeleteOpen = true)}>Delete</Button>
    {/snippet}
  </PageHeader>

  <div class="u-main-body">
    {#if loading && !server}
      <EmptyState title="Loading server…" />
    {/if}

    {#if error}
      <Callout tone="danger" word="Error">{error}</Callout>
    {/if}

    {#if server?.cluster_warning}
      <Callout tone="warning" word="Cluster">{server.cluster_warning}</Callout>
    {/if}

    {#if activeTab === 'console'}
      <section class="u-section">
        <div class="u-section-head">
          <h2 class="u-section-title">Live Console</h2>
          <span class="u-section-aside u-mono">{wsConnected ? 'connected' : 'disconnected'}</span>
        </div>

        <div class="a-console-wrap">
          <div bind:this={consoleEl} class="a-console-body">
            {#if logLines.length === 0}
              <span class="u-muted">Waiting for console output…</span>
            {:else}
              {#each logLines as line, idx (idx)}
                <span class="a-console-line">{line}</span>
              {/each}
            {/if}
          </div>
          <form class="a-console-input-row" onsubmit={sendConsoleCommand}>
            <span class="a-console-prompt">&gt;</span>
            <input
              bind:value={commandInput}
              type="text"
              class="a-console-input"
              placeholder="Send command to stdin (e.g. say hello, stop)…"
            />
            <Button type="submit" size="sm">Send</Button>
          </form>
        </div>
      </section>
    {:else if activeTab === 'files'}
      <section class="u-section">
        <div class="u-toolbar">
          {#if currentPath}
            <Button
              size="sm"
              onclick={() => void loadFiles(currentPath.split('/').slice(0, -1).join('/'))}
            >
              Up
            </Button>
          {/if}
          <span class="u-mono u-muted">/{currentPath}</span>
          <span class="u-spacer"></span>
          <Button size="sm" icon="refresh" onclick={() => void loadFiles(currentPath)}>Refresh</Button>
        </div>

        {#if fileMessage}
          <Callout tone="info" word="Files">{fileMessage}</Callout>
        {/if}

        {#if editingFilePath}
          <div class="u-section">
            <div class="u-section-head">
              <h2 class="u-section-title u-mono">{editingFilePath}</h2>
              <div style="display: flex; gap: 8px">
                <Button size="sm" variant="ghost" onclick={() => (editingFilePath = null)}>
                  Close
                </Button>
                <Button size="sm" variant="primary" onclick={saveFile}>Save file</Button>
              </div>
            </div>
            <textarea bind:value={editingContent} class="a-editor-area"></textarea>
          </div>
        {:else}
          <Table
            columns={fileColumns}
            rows={files as FileRow[]}
            rowKey={(r) => r.path}
            onrowclick={(row) => void openEntry(row)}
          >
            {#snippet rowActions(row)}
              <Button size="sm" variant="ghost" onclick={() => (deleteFileTarget = row)}>
                Delete
              </Button>
            {/snippet}
            {#snippet empty()}
              Directory is empty or pod is stopped.
            {/snippet}
          </Table>
        {/if}
      </section>
    {:else if activeTab === 'configuration'}
      <section class="a-split">
        <form class="a-form-stack" onsubmit={saveConfig}>
          <div class="a-grid-2">
            <Select bind:value={preferredNode} label="Preferred node" options={nodeOptions} />
            <Select
              value={schedulingMode}
              label="Scheduling mode"
              options={schedulingOptions}
              onchange={(v) => {
                schedulingMode = v === 'pinned' ? 'pinned' : 'preferred';
              }}
            />
          </div>

          <div class="u-section">
            <h2 class="u-section-title">Environment Variables</h2>
            {#each Object.keys(envVars) as key (key)}
              <Input
                value={envVars[key] ?? ''}
                oninput={(ev) => {
                  envVars = { ...envVars, [key]: (ev.currentTarget as HTMLInputElement).value };
                }}
                label={key}
                mono
              />
            {/each}
          </div>

          <div style="display: flex; justify-content: flex-end">
            <Button type="submit" variant="primary" loading={savingConfig}>
              Save configuration
            </Button>
          </div>
        </form>

        <div class="u-section">
          <h2 class="u-section-title">Rendered Kubernetes YAML</h2>
          <div class="u-code">
            <pre><code>{renderedYaml}</code></pre>
          </div>
        </div>
      </section>
    {:else}
      <section class="u-section">
        <div class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Port Name</th>
                <th>Container Port</th>
                <th>Protocol</th>
                <th>Exposure</th>
                <th>External Endpoint</th>
              </tr>
            </thead>
            <tbody>
              {#each server?.ports || [] as p (p.id)}
                <tr>
                  <td><span class="u-name">{p.name}</span></td>
                  <td class="is-mono">{p.port}</td>
                  <td class="is-mono">{p.protocol}</td>
                  <td class="is-mono">{p.exposure}</td>
                  <td class="is-mono">
                    {p.external_ip
                      ? `${p.external_ip}:${p.external_port || p.port}`
                      : 'pending / internal'}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </section>
    {/if}
  </div>

  <ConfirmDialog
    open={confirmKillOpen}
    title={`Force kill ${server?.name || 'server'}?`}
    description="Immediately terminates the StatefulSet pod without a graceful save."
    confirmLabel="Force kill"
    tone="danger"
    onclose={() => (confirmKillOpen = false)}
    onconfirm={() => void sendPower('kill')}
  />

  <ConfirmDialog
    open={confirmDeleteOpen}
    title={`Delete ${server?.name || 'server'}?`}
    description="Deletes the Kubernetes StatefulSet, Services, PVC, and database record permanently."
    confirmLabel="Delete permanently"
    tone="danger"
    loading={deletingServer}
    onclose={() => (confirmDeleteOpen = false)}
    onconfirm={deleteServer}
  />

  <ConfirmDialog
    open={Boolean(deleteFileTarget)}
    title={`Delete ${deleteFileTarget?.name || ''}?`}
    description="Removes this file or directory from the server volume."
    confirmLabel="Delete"
    tone="danger"
    onclose={() => (deleteFileTarget = null)}
    onconfirm={confirmDeleteFile}
  />
</div>
