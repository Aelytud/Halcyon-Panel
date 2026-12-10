<script lang="ts">
  import { tick } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Badge,
    Button,
    Callout,
    Card,
    Checkbox,
    ConfirmDialog,
    CopyValue,
    EmptyState,
    Gauge,
    Input,
    KeyValue,
    PageHeader,
    Select,
    Status,
    SubNav,
    Table,
    errorMessage,
    pushToast,
    type SubNavItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { consoleWsUrl } from '$lib/api/halcyon.js';
  import { session } from '$lib/state/session.svelte.js';
  import {
    statusTone,
    type ClusterNode,
    type FileEntry,
    type Group,
    type NodesResponse,
    type Server,
    type UserSummary
  } from '$lib/types/halcyon.js';

  type FileRow = FileEntry & Record<string, unknown>;
  interface ServerGrant {
    id: string;
    principalType: 'user' | 'group';
    principalId: string;
    principalName: string;
    permissions: string[];
  }

  const SERVER_GRANT_PERMS = [
    { key: 'server.view', label: 'View server' },
    { key: 'server.power', label: 'Power control' },
    { key: 'server.console.read', label: 'Read console' },
    { key: 'server.console.write', label: 'Send commands' },
    { key: 'server.files.read', label: 'Browse files' },
    { key: 'server.files.write', label: 'Edit files' },
    { key: 'server.config.edit', label: 'Startup & config' }
  ];

  const serverId = $derived(String(page.params.id ?? ''));
  const canPower = $derived(session.can('server.power'));
  const canDelete = $derived(session.can('server.delete'));
  const canEditConfig = $derived(session.can('server.config.edit'));

  let server = $state<Server | null>(null);
  let nodes = $state<ClusterNode[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let activeTab = $state('console');

  let confirmDeleteOpen = $state(false);
  let confirmKillOpen = $state(false);
  let deletingServer = $state(false);
  let deleteFileTarget = $state<FileEntry | null>(null);

  // Console state
  let logLines = $state<string[]>([]);
  let commandInput = $state('');
  let wsConnected = $state(false);
  let socket: WebSocket | null = null;
  let consoleEl = $state<HTMLElement | null>(null);

  // Files state
  let currentPath = $state('');
  let files = $state<FileEntry[]>([]);
  let editingFilePath = $state<string | null>(null);
  let editingContent = $state('');
  let fileMessage = $state<string | null>(null);

  // Startup / config state
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let envVars = $state<Record<string, string>>({});
  let renderedYaml = $state('');
  let savingConfig = $state(false);

  // Per-server sub-users & groups grants
  let grants = $state<ServerGrant[]>([]);
  let users = $state<UserSummary[]>([]);
  let syncedGroups = $state<Group[]>([]);
  let grantType = $state<'user' | 'group'>('user');
  let grantTargetId = $state('');
  let grantPerms = $state<string[]>(['server.view', 'server.console.read']);
  let savingGrant = $state(false);

  const subNavItems = $derived<SubNavItem[]>([
    { id: 'console', label: 'Console', icon: 'terminal' },
    { id: 'files', label: 'Files', icon: 'folder-open' },
    { id: 'network', label: 'Network', icon: 'network', count: server?.ports.length ?? 0 },
    { id: 'startup', label: 'Startup & Config', icon: 'sliders' },
    { id: 'users', label: 'Sub-Users', icon: 'users', count: grants.length },
    { id: 'settings', label: 'Settings', icon: 'settings' }
  ]);

  const nodeOptions = $derived([
    { value: '', label: 'Auto (cluster scheduler)' },
    ...nodes.map((n) => ({ value: n.name, label: n.name }))
  ]);

  const primaryEndpoint = $derived.by(() => {
    const p = server?.ports.find((x) => x.exposure !== 'internal') ?? server?.ports[0];
    if (!p) return null;
    return p.externalIp ? `${p.externalIp}:${p.externalPort || p.port}` : `:${p.externalPort || p.port}`;
  });

  async function loadServer(): Promise<void> {
    loading = true;
    error = null;
    try {
      const res = await api.get<Server>(`/servers/${serverId}`);
      server = res;
      preferredNode = res.preferredNode || '';
      schedulingMode = res.schedulingMode;
      envVars = { ...res.envVars };
    } catch (err) {
      error = errorMessage(err);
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
        if (consoleEl) consoleEl.scrollTop = consoleEl.scrollHeight;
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
      const res = await api.post<Server>(`/servers/${serverId}/power`, { action });
      server = res;
      confirmKillOpen = false;
      pushToast({ title: `Power: ${action}`, tone: 'info' });
      if (action === 'start' || action === 'restart') {
        setTimeout(connectConsole, 1000);
      }
    } catch (err) {
      error = errorMessage(err);
    }
  }

  async function deleteServer(): Promise<void> {
    deletingServer = true;
    try {
      await api.delete(`/servers/${serverId}`);
      confirmDeleteOpen = false;
      pushToast({ title: 'Server deleted', tone: 'info' });
      await goto('/');
    } catch (err) {
      error = errorMessage(err);
    } finally {
      deletingServer = false;
    }
  }

  async function loadFiles(path = currentPath): Promise<void> {
    fileMessage = null;
    try {
      const res = await api.get<{ path: string; entries: FileEntry[] }>(
        `/servers/${serverId}/files?path=${encodeURIComponent(path)}`
      );
      currentPath = res.path;
      files = res.entries;
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function openEntry(entry: FileEntry): Promise<void> {
    if (entry.isDir) {
      await loadFiles(entry.path);
      return;
    }
    try {
      const res = await api.get<{ path: string; content: string }>(
        `/servers/${serverId}/files?path=${encodeURIComponent(entry.path)}&raw=true`
      );
      editingFilePath = res.path;
      editingContent = res.content;
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function saveFile(): Promise<void> {
    if (!editingFilePath) return;
    try {
      await api.put(`/servers/${serverId}/files`, { path: editingFilePath, content: editingContent });
      pushToast({ title: 'File saved', description: editingFilePath, tone: 'success' });
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function confirmDeleteFile(): Promise<void> {
    if (!deleteFileTarget) return;
    const path = deleteFileTarget.path;
    try {
      await api.delete(`/servers/${serverId}/files?path=${encodeURIComponent(path)}`);
      deleteFileTarget = null;
      await loadFiles(currentPath);
      pushToast({ title: `Deleted ${path}`, tone: 'info' });
    } catch (err) {
      fileMessage = errorMessage(err);
      deleteFileTarget = null;
    }
  }

  async function loadYaml(): Promise<void> {
    try {
      const res = await api.get<{ yaml: string }>(`/servers/${serverId}/yaml`);
      renderedYaml = res.yaml;
    } catch {
      renderedYaml = '';
    }
  }

  async function saveConfig(ev: Event): Promise<void> {
    ev.preventDefault();
    savingConfig = true;
    try {
      const res = await api.patch<Server>(`/servers/${serverId}`, {
        preferredNode,
        schedulingMode,
        envVars
      });
      server = res;
      await loadYaml();
      pushToast({ title: 'Startup & config saved', tone: 'success' });
    } catch (err) {
      error = errorMessage(err);
    } finally {
      savingConfig = false;
    }
  }

  async function loadUsersAndGrants(): Promise<void> {
    try {
      const [gList, uList, grpList] = await Promise.all([
        api.get<ServerGrant[]>(`/servers/${serverId}/permissions`),
        api.get<UserSummary[]>('/rbac/users').catch(() => [] as UserSummary[]),
        api.get<Group[]>('/rbac/synced-groups').catch(() => [] as Group[])
      ]);
      grants = gList;
      users = uList;
      syncedGroups = grpList;
      if (!grantTargetId) {
        grantTargetId = grantType === 'user' ? (uList[0]?.id ?? '') : (grpList[0]?.id ?? '');
      }
    } catch {
      // ignore if user lacks view rights
    }
  }

  async function saveGrant(ev: Event): Promise<void> {
    ev.preventDefault();
    if (!grantTargetId) return;
    savingGrant = true;
    try {
      await api.post(`/servers/${serverId}/permissions`, {
        principalType: grantType,
        principalId: grantTargetId,
        permissions: grantPerms
      });
      await loadUsersAndGrants();
      pushToast({ title: 'Server access grant updated', tone: 'success' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      savingGrant = false;
    }
  }

  async function removeGrant(grantId: string): Promise<void> {
    await api.delete(`/servers/${serverId}/permissions/${grantId}`);
    grants = grants.filter((g) => g.id !== grantId);
    pushToast({ title: 'Access grant removed', tone: 'info' });
  }

  $effect(() => {
    if (activeTab === 'files') void loadFiles('');
    if (activeTab === 'startup') void loadYaml();
    if (activeTab === 'users') void loadUsersAndGrants();
  });

  $effect(() => {
    void serverId;
    void loadServer();
    connectConsole();
    void api
      .get<NodesResponse>('/nodes')
      .then((nres) => (nodes = nres.nodes))
      .catch(() => {});

    return () => {
      socket?.close();
      socket = null;
    };
  });

  const fileColumns: TableColumn<FileRow>[] = [
    { key: 'name', label: 'Name', mono: true },
    { key: 'type', label: 'Type', muted: true, text: (r) => (r.isDir ? 'dir' : 'file') },
    { key: 'size', label: 'Size', num: true, mono: true, text: (r) => (r.isDir ? '–' : r.size) },
    { key: 'modified', label: 'Modified', mono: true, muted: true, text: (r) => r.modified || '–' }
  ];
</script>

<div class="u-main-col">
  <div class="h-sticky-bar">
    <div style="display: flex; align-items: center; gap: var(--space-3)">
      <Button size="sm" variant="ghost" icon="arrow-left" href="/">Servers</Button>
      <div>
        <div style="display: flex; align-items: center; gap: var(--space-2)">
          <strong style="font-size: 16px">{server?.name || 'Server'}</strong>
          {#if server}
            <Status tone={statusTone(server.status)}>{server.status}</Status>
          {/if}
        </div>
        <div style="font-size: 12px; color: var(--ink-muted)">
          {server ? `${server.templateSlug} · ${server.runtime} · ${server.activeNode || server.preferredNode || 'auto'}` : ''}
        </div>
      </div>
    </div>

    <div style="display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2)">
      {#if primaryEndpoint}
        <CopyValue value={primaryEndpoint} />
      {/if}
      {#if canPower}
        <Button size="sm" variant="primary" icon="play" onclick={() => void sendPower('start')}>Start</Button>
        <Button size="sm" variant="secondary" icon="refresh" onclick={() => void sendPower('restart')}>Restart</Button>
        <Button size="sm" variant="ghost" icon="stop" onclick={() => void sendPower('stop')}>Stop</Button>
        <Button size="sm" variant="danger" onclick={() => (confirmKillOpen = true)}>Kill</Button>
      {/if}
    </div>
  </div>

  <PageHeader
    breadcrumbs={[{ label: 'Servers', href: '/' }, { label: server?.name || serverId }]}
    title={server?.name || 'Loading…'}
  />

  <div class="u-main-body" style="padding: 0 var(--space-6) var(--space-8); display: flex; flex-direction: column; gap: var(--space-4)">
    <SubNav items={subNavItems} bind:active={activeTab} />

    {#if loading && !server}
      <EmptyState title="Loading server…" />
    {/if}
    {#if error}
      <Callout tone="danger" word="Error">{error}</Callout>
    {/if}
    {#if server?.clusterWarning}
      <Callout tone="warning" word="Cluster">{server.clusterWarning}</Callout>
    {/if}

    {#if activeTab === 'console'}
      <div class="h-console-layout">
        <div class="a-console-wrap">
          <div bind:this={consoleEl} class="a-console-body">
            {#if logLines.length === 0}
              <span class="u-muted">
                {wsConnected ? 'Connected — waiting for container stdout…' : 'Console disconnected'}
              </span>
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
              placeholder="Send command to server stdin…"
            />
            <Button type="submit" size="sm">Send</Button>
          </form>
        </div>

        {#if server}
          <div style="display: flex; flex-direction: column; gap: var(--space-3)">
            <Card title="Resource allocation">
              <div style="display: grid; grid-template-columns: repeat(2, 1fr); gap: var(--space-2)">
                <Gauge
                  value={server.status === 'running' ? 32 : 0}
                  min={0}
                  max={100}
                  label="CPU"
                  unit="%"
                  sub={server.resourceLimits.cpuLimit}
                  size={100}
                />
                <Gauge
                  value={server.status === 'running' ? 46 : 0}
                  min={0}
                  max={100}
                  label="RAM"
                  unit="%"
                  sub={server.resourceLimits.memoryLimit}
                  size={100}
                />
              </div>
            </Card>
            <Card title="Runtime info">
              <KeyValue
                items={[
                  { label: 'Template', value: server.templateSlug, mono: true },
                  { label: 'Node', value: server.activeNode || server.preferredNode || 'auto', mono: true },
                  { label: 'Namespace', value: server.k8sNamespace, mono: true },
                  { label: 'Storage', value: `${server.storageSizeGi} GiB (${server.storageClass})` }
                ]}
              />
            </Card>
          </div>
        {/if}
      </div>
    {:else if activeTab === 'files'}
      <div style="display: flex; flex-direction: column; gap: var(--space-3)">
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
          <div style="display: flex; align-items: center; justify-content: space-between">
            <strong class="u-mono">{editingFilePath}</strong>
            <div style="display: flex; gap: var(--space-2)">
              <Button size="sm" variant="ghost" onclick={() => (editingFilePath = null)}>Close</Button>
              <Button size="sm" variant="primary" onclick={saveFile}>Save file</Button>
            </div>
          </div>
          <textarea bind:value={editingContent} class="a-editor-area"></textarea>
        {:else}
          <Table
            columns={fileColumns}
            rows={files as FileRow[]}
            rowKey={(r) => r.path}
            onrowclick={(row) => void openEntry(row)}
          >
            {#snippet rowActions(row)}
              <Button size="sm" variant="ghost" onclick={() => (deleteFileTarget = row)}>Delete</Button>
            {/snippet}
            {#snippet empty()}
              <EmptyState title="Empty directory" description="This directory has no files or the server pod is stopped." />
            {/snippet}
          </Table>
        {/if}
      </div>
    {:else if activeTab === 'network'}
      <Card title="Port allocations" description="Endpoints exposed via Kubernetes Service / LoadBalancer">
        <div style="display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: var(--space-3)">
          {#each server?.ports || [] as p (p.id)}
            <Card title={p.name} description={`Container port ${p.port}`}>
              {#snippet aside()}
                <Badge tone="info">{p.protocol}</Badge>
              {/snippet}
              <KeyValue
                items={[
                  { label: 'Exposure', value: p.exposure },
                  {
                    label: 'Endpoint',
                    value: p.externalIp ? `${p.externalIp}:${p.externalPort || p.port}` : 'pending / internal',
                    mono: true,
                    copy: Boolean(p.externalIp)
                  }
                ]}
              />
            </Card>
          {/each}
        </div>
      </Card>
    {:else if activeTab === 'startup'}
      <section class="a-split">
        <form class="a-form-stack" onsubmit={saveConfig}>
          <div class="a-grid-2">
            <Select bind:value={preferredNode} label="Preferred node" options={nodeOptions} />
            <Select
              value={schedulingMode}
              label="Scheduling mode"
              options={[
                { value: 'preferred', label: 'Preferred (soft)' },
                { value: 'pinned', label: 'Pinned (required)' }
              ]}
              onchange={(v) => (schedulingMode = v === 'pinned' ? 'pinned' : 'preferred')}
            />
          </div>
          <div style="display: flex; flex-direction: column; gap: var(--space-3)">
            <strong style="font-size: 13px">Startup environment variables</strong>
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
          {#if canEditConfig}
            <div style="display: flex; justify-content: flex-end">
              <Button type="submit" variant="primary" loading={savingConfig}>Save configuration</Button>
            </div>
          {/if}
        </form>
        <div style="display: flex; flex-direction: column; gap: var(--space-2)">
          <strong style="font-size: 13px">Rendered Kubernetes YAML</strong>
          <div class="u-code"><pre><code>{renderedYaml}</code></pre></div>
        </div>
      </section>
    {:else if activeTab === 'users'}
      <div style="display: flex; flex-direction: column; gap: var(--space-4)">
        <Card title="Existing server grants">
          {#if grants.length === 0}
            <EmptyState
              title="No explicit sub-user grants"
              description="The owner user or group controls this server unless you share it below."
            />
          {:else}
            <div style="display: flex; flex-direction: column; gap: var(--space-2)">
              {#each grants as grant (grant.id)}
                <div style="display: flex; align-items: center; justify-content: space-between; padding: var(--space-2); border: 1px solid var(--border-subtle); border-radius: var(--radius-md)">
                  <div>
                    <strong>{grant.principalName}</strong>
                    <Badge tone="neutral">{grant.principalType}</Badge>
                    <div style="font-size: 12px; color: var(--ink-muted)">{grant.permissions.join(', ')}</div>
                  </div>
                  {#if canEditConfig || session.isAdmin}
                    <Button size="sm" variant="ghost" icon="trash" onclick={() => void removeGrant(grant.id)}>
                      Revoke
                    </Button>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        </Card>

        {#if canEditConfig || session.isAdmin}
          <Card title="Grant server access to user or group">
            <form onsubmit={saveGrant} style="display: flex; flex-direction: column; gap: var(--space-3)">
              <div class="a-grid-2">
                <Select
                  label="Principal type"
                  value={grantType}
                  options={[
                    { value: 'user', label: 'User' },
                    { value: 'group', label: 'Authentik Group' }
                  ]}
                  onchange={(v) => {
                    grantType = v === 'group' ? 'group' : 'user';
                    grantTargetId = grantType === 'user' ? (users[0]?.id ?? '') : (syncedGroups[0]?.id ?? '');
                  }}
                />
                <Select
                  label={grantType === 'user' ? 'User' : 'Authentik Group'}
                  bind:value={grantTargetId}
                  options={grantType === 'user'
                    ? users.map((u) => ({ value: u.id, label: u.username }))
                    : syncedGroups.map((g) => ({ value: g.id, label: g.authentikGroupName }))}
                />
              </div>
              <div class="a-perm-grid">
                {#each SERVER_GRANT_PERMS as p (p.key)}
                  <Checkbox
                    label={p.label}
                    checked={grantPerms.includes(p.key)}
                    onchange={(checked) => {
                      grantPerms = checked
                        ? [...grantPerms, p.key]
                        : grantPerms.filter((x) => x !== p.key);
                    }}
                  />
                {/each}
              </div>
              <div>
                <Button type="submit" variant="primary" loading={savingGrant}>Save grant</Button>
              </div>
            </form>
          </Card>
        {/if}
      </div>
    {:else if activeTab === 'settings' && server}
      <Card title="Danger zone" description="Permanent operations for this server">
        <div style="display: flex; align-items: center; justify-content: space-between; gap: var(--space-3)">
          <div>
            <strong>Delete server {server.name}</strong>
            <div style="font-size: 13px; color: var(--ink-muted)">
              Removes the StatefulSet, persistent storage claim, services, and database record.
            </div>
          </div>
          {#if canDelete}
            <Button variant="danger" onclick={() => (confirmDeleteOpen = true)}>Delete server</Button>
          {/if}
        </div>
      </Card>
    {/if}
  </div>

  <ConfirmDialog
    open={confirmKillOpen}
    title={`Force kill ${server?.name || 'server'}?`}
    description="Immediately terminates the container without a graceful save."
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
