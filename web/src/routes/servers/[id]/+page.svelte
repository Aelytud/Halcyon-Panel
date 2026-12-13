<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Button,
    Callout,
    Checkbox,
    CodeEditor,
    ConfirmDialog,
    CopyValue,
    Drawer,
    EmptyState,
    FileBrowser,
    Input,
    KeyValue,
    KeyValueEditor,
    Card,
    Select,
    Sparkline,
    Status,
    Table,
    Tabs,
    Terminal,
    errorMessage,
    pushToast,
    type FileEntry as KitFileEntry,
    type KeyValueRow,
    type MenuItem,
    type TabItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { openConsole, type ConsoleSocket } from '$lib/api/halcyon.js';
  import { session } from '$lib/state/session.svelte.js';
  import {
    formatMi,
    formatUptime,
    isTransitioning,
    primaryAddress,
    statusTone,
    type ClusterNode,
    type FileEntry,
    type Group,
    type NodesResponse,
    type Server,
    type ServerPort,
    type ServerStats,
    type TemplateRecord,
    type UserSummary
  } from '$lib/types/halcyon.js';

  type Power = 'start' | 'stop' | 'restart' | 'kill';
  interface Grant {
    id: string;
    principalType: 'user' | 'group';
    principalId: string;
    principalName: string;
    permissions: string[];
  }

  const GRANT_GROUPS: { title: string; perms: { key: string; label: string }[] }[] = [
    { title: 'Server', perms: [{ key: 'server.view', label: 'See the server' }, { key: 'server.power', label: 'Start, stop and restart' }] },
    { title: 'Console', perms: [{ key: 'server.console.read', label: 'Read the console' }, { key: 'server.console.write', label: 'Send commands' }] },
    { title: 'Files', perms: [{ key: 'server.files.read', label: 'Browse and download' }, { key: 'server.files.write', label: 'Edit, upload and delete' }] },
    { title: 'Configuration', perms: [{ key: 'server.config.edit', label: 'Change startup variables and node' }] }
  ];
  const ALL_PERMS = GRANT_GROUPS.flatMap((g) => g.perms);

  const serverId = $derived(String(page.params.id ?? ''));
  const canPower = $derived(session.can('server.power'));
  const canDelete = $derived(session.can('server.delete'));
  const canEditConfig = $derived(session.can('server.config.edit'));
  const canWriteFiles = $derived(session.can('server.files.write'));
  const canConsole = $derived(session.can('server.console.write'));
  const canShare = $derived(canEditConfig || session.isAdmin);

  let server = $state<Server | null>(null);
  let template = $state<TemplateRecord | null>(null);
  let nodes = $state<ClusterNode[]>([]);
  let error = $state<string | null>(null);
  let confirm = $state<'kill' | 'delete' | null>(null);
  let grants = $state<Grant[]>([]);

  // --- Tabs: ?tab= keeps the place on reload and makes tabs linkable ---------------
  const tab = $derived(page.url.searchParams.get('tab') ?? 'console');
  const tabs = $derived<TabItem[]>([
    { value: 'console', label: 'Console' },
    { value: 'files', label: 'Files' },
    { value: 'startup', label: 'Startup' },
    { value: 'network', label: 'Network', count: server?.ports.length },
    { value: 'users', label: 'Users', count: grants.length || undefined },
    { value: 'settings', label: 'Settings' }
  ]);
  function setTab(v: string): void {
    const url = new URL(page.url);
    if (v === 'console') url.searchParams.delete('tab');
    else url.searchParams.set('tab', v);
    void goto(url, { replaceState: true, noScroll: true, keepFocus: true });
  }

  // --- Server + stats -----------------------------------------------------------------
  let stats = $state<ServerStats | null>(null);
  let cpuHistory = $state<number[]>([]);
  let memHistory = $state<number[]>([]);

  async function loadServer(): Promise<void> {
    try {
      const s = await api.get<Server>(`/servers/${serverId}`);
      const first = !server || server.id !== s.id;
      server = s;
      if (first) resetStartup(s);
      error = null;
    } catch (err) {
      error = errorMessage(err);
    }
  }

  async function loadStats(): Promise<void> {
    try {
      const s = await api.get<ServerStats>(`/servers/${serverId}/stats`);
      stats = s;
      cpuHistory = [...cpuHistory, s.cpuPct].slice(-40);
      memHistory = [...memHistory, s.memoryMi].slice(-40);
    } catch {
      stats = null;
    }
  }

  $effect(() => {
    void serverId;
    server = null;
    stats = null;
    cpuHistory = [];
    memHistory = [];
    void loadServer();
    void loadStats();
    void api.get<NodesResponse>('/nodes').then((n) => (nodes = n.nodes)).catch(() => {});
    const t = setInterval(() => {
      void loadServer();
      void loadStats();
    }, 3000);
    return () => clearInterval(t);
  });

  $effect(() => {
    const slug = server?.templateSlug;
    if (!slug || template?.slug === slug) return;
    void api
      .get<TemplateRecord[]>('/templates')
      .then((list) => {
        template = list.find((t) => t.slug === slug) ?? null;
        if (server) resetStartup(server);
      })
      .catch(() => {});
  });

  async function power(action: Power): Promise<void> {
    try {
      server = await api.post<Server>(`/servers/${serverId}/power`, { action });
      pushToast({ title: `${server.name}: ${action}`, tone: 'info' });
      if (action === 'start' || action === 'restart') setTimeout(() => void connect(), 800);
    } catch (err) {
      pushToast({ title: 'Power action failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      confirm = null;
    }
  }

  const running = $derived(server ? server.status !== 'stopped' : false);
  const address = $derived(server ? primaryAddress(server) : null);

  // --- Console --------------------------------------------------------------------------
  let lines = $state<string[]>([]);
  let history = $state<string[]>([]);
  let socket: ConsoleSocket | null = null;
  let connected = $state(false);

  async function connect(): Promise<void> {
    socket?.close();
    lines = [];
    const ws = await openConsole(serverId);
    ws.onopen = () => (connected = true);
    ws.onclose = () => (connected = false);
    ws.onmessage = (ev) => (lines = [...lines, String(ev.data)]);
    socket = ws;
  }

  $effect(() => {
    void serverId;
    void connect();
    return () => {
      socket?.close();
      socket = null;
    };
  });

  function send(cmd: string): void {
    if (!socket || socket.readyState !== 1) return;
    socket.send(cmd);
    lines = [...lines, `\x1b[2m> ${cmd}\x1b[0m`];
    history = [...history, cmd].slice(-50);
  }

  // --- Files ----------------------------------------------------------------------------
  let path = $state('/');
  let entries = $state<FileEntry[]>([]);
  let filesLoading = $state(false);
  let filesError = $state<string | null>(null);
  let editing = $state<{ path: string; content: string; original: string } | null>(null);
  let deleteTarget = $state<string | null>(null);
  let newFileName = $state('');
  let newFileOpen = $state(false);

  const kitEntries = $derived<KitFileEntry[]>(
    entries.map((e) => ({ name: e.name, dir: e.isDir, size: e.isDir ? undefined : e.size, modified: e.modified ?? undefined }))
  );

  async function loadFiles(p = path): Promise<void> {
    filesLoading = true;
    filesError = null;
    try {
      const rel = p.replace(/^\/+/, '');
      const res = await api.get<{ path: string; entries: FileEntry[] }>(`/servers/${serverId}/files?path=${encodeURIComponent(rel)}`);
      path = '/' + res.path.replace(/^\/+/, '');
      entries = res.entries;
    } catch (err) {
      filesError = errorMessage(err);
    } finally {
      filesLoading = false;
    }
  }

  async function openFile(p: string): Promise<void> {
    try {
      const res = await api.get<{ path: string; content: string }>(`/servers/${serverId}/files?path=${encodeURIComponent(p.replace(/^\/+/, ''))}&raw=true`);
      editing = { path: p, content: res.content, original: res.content };
    } catch (err) {
      pushToast({ title: 'Could not open file', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function saveFile(): Promise<void> {
    if (!editing) return;
    try {
      await api.put(`/servers/${serverId}/files`, { path: editing.path.replace(/^\/+/, ''), content: editing.content });
      editing = { ...editing, original: editing.content };
      pushToast({ title: 'Saved', description: editing.path, tone: 'success' });
      void loadFiles();
    } catch (err) {
      pushToast({ title: 'Save failed', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function deleteFile(): Promise<void> {
    if (!deleteTarget) return;
    const p = deleteTarget;
    try {
      await api.delete(`/servers/${serverId}/files?path=${encodeURIComponent(p.replace(/^\/+/, ''))}`);
      pushToast({ title: 'Deleted', description: p, tone: 'info' });
      await loadFiles();
    } catch (err) {
      pushToast({ title: 'Delete failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      deleteTarget = null;
    }
  }

  function createFile(ev: Event): void {
    ev.preventDefault();
    const name = newFileName.trim();
    if (!name) return;
    editing = { path: (path.endsWith('/') ? path : path + '/') + name, content: '', original: '\u0000' };
    newFileOpen = false;
    newFileName = '';
  }

  function fileMenu(e: KitFileEntry): MenuItem[] {
    const full = (path.endsWith('/') ? path : path + '/') + e.name;
    return [
      e.dir ? { label: 'Open folder', onSelect: () => void loadFiles(full) } : { label: 'Edit', onSelect: () => void openFile(full) },
      { label: 'Copy path', onSelect: () => void navigator.clipboard?.writeText(full) },
      { separator: true },
      { label: 'Delete', danger: true, disabled: !canWriteFiles, onSelect: () => (deleteTarget = full) }
    ];
  }

  function languageOf(p: string): 'yaml' | 'json' | 'ini' | 'shell' | 'text' {
    if (/\.ya?ml$/.test(p)) return 'yaml';
    if (/\.json$/.test(p)) return 'json';
    if (/\.(properties|ini|cfg|conf|toml|txt)$/.test(p)) return 'ini';
    if (/\.(sh|bash)$/.test(p)) return 'shell';
    return 'text';
  }

  $effect(() => {
    if (tab === 'files' && server) void loadFiles('/');
  });

  // --- Startup ---------------------------------------------------------------------------
  let variables = $state<KeyValueRow[]>([]);
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let yaml = $state('');
  let savingStartup = $state(false);

  function resetStartup(s: Server): void {
    const defs = template?.spec.spec.variables ?? [];
    const known = new Set(defs.map((d) => d.key));
    variables = [
      ...defs.map((d) => ({
        key: d.key,
        value: s.envVars[d.key] ?? d.default,
        fixedKey: true,
        secret: /PASS|TOKEN|SECRET/.test(d.key),
        description: `${d.label}. ${d.description}`
      })),
      ...Object.entries(s.envVars)
        .filter(([k]) => !known.has(k))
        .map(([key, value]) => ({ key, value, secret: /PASS|TOKEN|SECRET/.test(key) }))
    ];
    preferredNode = s.preferredNode ?? '';
    schedulingMode = s.schedulingMode;
  }

  const startupCommand = $derived.by(() => {
    const cmd = template?.spec.spec.startup.command ?? '';
    const env = Object.fromEntries(variables.map((v) => [v.key, v.secret ? '••••' : v.value]));
    const memMi = server ? parseInt(server.resourceLimits.memoryLimit) * 1024 : 0;
    return cmd.replace(/\{\{(\w+)\}\}/g, (_, k: string) => (k === 'SERVER_MEMORY' ? String(memMi) : (env[k] ?? `{{${k}}}`)));
  });

  const startupDirty = $derived(
    server !== null &&
      (preferredNode !== (server.preferredNode ?? '') ||
        schedulingMode !== server.schedulingMode ||
        JSON.stringify(Object.fromEntries(variables.map((v) => [v.key, v.value]))) !== JSON.stringify(server.envVars))
  );

  async function saveStartup(): Promise<void> {
    savingStartup = true;
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, {
        preferredNode,
        schedulingMode,
        envVars: Object.fromEntries(variables.filter((v) => v.key).map((v) => [v.key, v.value]))
      });
      resetStartup(server);
      await loadYaml();
      pushToast({ title: 'Startup saved', description: running ? 'Restart the server to apply it.' : undefined, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Save failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingStartup = false;
    }
  }

  async function loadYaml(): Promise<void> {
    try {
      yaml = (await api.get<{ yaml: string }>(`/servers/${serverId}/yaml`)).yaml;
    } catch {
      yaml = '';
    }
  }

  $effect(() => {
    if (tab === 'startup' && server) void loadYaml();
  });

  // --- Users -----------------------------------------------------------------------------
  let users = $state<UserSummary[]>([]);
  let groups = $state<Group[]>([]);
  let grantDrawer = $state(false);
  let grantType = $state<'user' | 'group'>('user');
  let grantTarget = $state('');
  let grantPerms = $state<string[]>(['server.view', 'server.console.read']);
  let savingGrant = $state(false);

  async function loadGrants(): Promise<void> {
    try {
      const [g, u, gr] = await Promise.all([
        api.get<Grant[]>(`/servers/${serverId}/permissions`),
        api.get<UserSummary[]>('/rbac/users').catch(() => [] as UserSummary[]),
        api.get<Group[]>('/rbac/synced-groups').catch(() => [] as Group[])
      ]);
      grants = g;
      users = u;
      groups = gr;
    } catch {
      grants = [];
    }
  }

  $effect(() => {
    void serverId;
    void loadGrants();
  });

  function editGrant(g: Grant | null): void {
    grantType = g?.principalType ?? 'user';
    grantTarget = g?.principalId ?? '';
    grantPerms = g ? [...g.permissions] : ['server.view', 'server.console.read'];
    grantDrawer = true;
  }

  async function saveGrant(): Promise<void> {
    if (!grantTarget) return;
    savingGrant = true;
    try {
      await api.post(`/servers/${serverId}/permissions`, { principalType: grantType, principalId: grantTarget, permissions: grantPerms });
      await loadGrants();
      grantDrawer = false;
      pushToast({ title: 'Access saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save access', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingGrant = false;
    }
  }

  async function revoke(g: Grant): Promise<void> {
    await api.delete(`/servers/${serverId}/permissions/${g.id}`);
    grants = grants.filter((x) => x.id !== g.id);
    pushToast({ title: `Removed ${g.principalName}`, tone: 'info' });
  }

  const grantColumns: TableColumn<Grant>[] = [
    { key: 'principalName', label: 'User or group', render: principalCell },
    { key: 'permissions', label: 'Can', text: (g) => (g.permissions.length === ALL_PERMS.length ? 'Everything' : ALL_PERMS.filter((p) => g.permissions.includes(p.key)).map((p) => p.label.toLowerCase()).join(', ')) }
  ];

  const portColumns: TableColumn<ServerPort>[] = [
    { key: 'name', label: 'Name' },
    { key: 'port', label: 'Container port', mono: true, num: true },
    { key: 'protocol', label: 'Protocol', mono: true },
    { key: 'exposure', label: 'Exposure' },
    { key: 'endpoint', label: 'Public address', render: endpointCell }
  ];

  // --- Settings --------------------------------------------------------------------------
  let rename = $state('');
  $effect(() => {
    if (server && !rename) rename = server.name;
  });

  async function saveName(ev: Event): Promise<void> {
    ev.preventDefault();
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, { name: rename.trim() });
      pushToast({ title: 'Renamed', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Rename failed', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function deleteServer(): Promise<void> {
    try {
      await api.delete(`/servers/${serverId}`);
      pushToast({ title: `${server?.name ?? 'Server'} deleted`, tone: 'info' });
      await goto('/');
    } catch (err) {
      pushToast({ title: 'Delete failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      confirm = null;
    }
  }

  const nodeOptions = $derived([{ value: '', label: 'Any node (scheduler decides)' }, ...nodes.map((n) => ({ value: n.name, label: `${n.name}${n.ready ? '' : ' (not ready)'}` }))]);
</script>

{#snippet principalCell(g: Grant)}
  <button type="button" class="sd-link" onclick={() => editGrant(g)} disabled={!canShare}>
    <strong>{g.principalName}</strong>
    <span class="u-muted">{g.principalType === 'group' ? 'Group' : 'User'}</span>
  </button>
{/snippet}

{#snippet endpointCell(p: ServerPort)}
  {#if p.externalIp}<CopyValue value={`${p.externalIp}:${p.externalPort || p.port}`} />{:else}<span class="u-muted">{p.exposure === 'internal' ? 'Cluster only' : 'Waiting for an address'}</span>{/if}
{/snippet}

{#snippet stat(label: string, value: string, sub?: string)}
  <div class="sd-stat">
    <span class="sd-stat-label">{label}</span>
    <span class="sd-stat-value">{value}</span>
    {#if sub}<span class="sd-stat-sub u-muted">{sub}</span>{/if}
  </div>
{/snippet}

<div class="u-main-col">
  <header class="sd-head">
    <div class="sd-crumbs"><a href="/">Servers</a><span aria-hidden="true">/</span><span>{server?.name ?? serverId}</span></div>
    <div class="sd-title-row">
      <div class="sd-title">
        <h1>{server?.name ?? 'Loading…'}</h1>
        {#if server}
          <Status tone={statusTone(server.status)} busy={isTransitioning(server.status)}>{server.status}</Status>
        {/if}
      </div>
      {#if server && canPower}
        <div class="sd-power" role="group" aria-label="Power">
          <Button size="sm" variant="primary" icon="play" disabled={running} onclick={() => void power('start')}>Start</Button>
          <Button size="sm" icon="refresh" disabled={!running} onclick={() => void power('restart')}>Restart</Button>
          <Button size="sm" icon="stop" disabled={!running} onclick={() => void power('stop')}>Stop</Button>
          <Button size="sm" variant="danger" disabled={!running} onclick={() => (confirm = 'kill')}>Kill</Button>
        </div>
      {/if}
    </div>
    {#if server}
      <div class="sd-sub u-muted">
        {#if address}<CopyValue value={address} />{/if}
        <span>{template?.name ?? server.templateSlug}</span>
        <span>{server.activeNode || server.preferredNode || 'any node'}</span>
      </div>
    {/if}
    <Tabs items={tabs} value={tab} onchange={setTab} />
  </header>

  <div class="u-main-body sd-body">
    {#if error}<Callout tone="danger" word="Error">{error}</Callout>{/if}
    {#if server?.clusterWarning}<Callout tone="warning" word="Cluster">{server.clusterWarning}</Callout>{/if}

    {#if tab === 'console'}
      <div class="sd-console">
        <Terminal
          {lines}
          {history}
          height="calc(100vh - 330px)"
          prompt="container@halcyon~"
          placeholder={running ? 'Type a command, ↑ for history' : 'Start the server to send commands'}
          disabled={!connected || !running || !canConsole}
          disabledText={!canConsole ? 'You can read but not send commands' : running ? 'Connecting…' : 'Server is offline'}
          onsubmit={send}
        />
        <aside class="sd-side">
          {@render stat('Address', address ?? '—')}
          {@render stat('Uptime', stats ? formatUptime(stats.uptimeSec) : '—', stats?.players ? `${stats.players.online} of ${stats.players.max} players online` : undefined)}
          <div class="sd-stat">
            <span class="sd-stat-label">CPU</span>
            <span class="sd-stat-value">{stats?.running ? `${stats.cpuPct} %` : 'Offline'}</span>
            <span class="sd-stat-sub u-muted">Limit {stats ? stats.cpuLimitPct : '—'} %</span>
            {#if cpuHistory.length > 1}<Sparkline data={cpuHistory} min={0} width={220} height={36} label="CPU over the last two minutes" />{/if}
          </div>
          <div class="sd-stat">
            <span class="sd-stat-label">Memory</span>
            <span class="sd-stat-value">{stats?.running ? formatMi(stats.memoryMi) : 'Offline'}</span>
            <span class="sd-stat-sub u-muted">of {stats ? formatMi(stats.memoryLimitMi) : server?.resourceLimits.memoryLimit}</span>
            {#if memHistory.length > 1}<Sparkline data={memHistory} min={0} width={220} height={36} label="Memory over the last two minutes" />{/if}
          </div>
          {@render stat('Disk', stats ? formatMi(stats.diskMi) : '—', stats ? `of ${formatMi(stats.diskLimitMi)}` : undefined)}
          {@render stat('Network', stats?.running ? `↓ ${stats.netRxKbps} kb/s` : '—', stats?.running ? `↑ ${stats.netTxKbps} kb/s` : undefined)}
        </aside>
      </div>
    {:else if tab === 'files'}
      {#if filesError}<Callout tone="danger" word="Files">{filesError}</Callout>{/if}
      <FileBrowser
        {path}
        entries={kitEntries}
        loading={filesLoading}
        rootLabel="container"
        onnavigate={(p) => void loadFiles(p)}
        onopen={(_, p) => void openFile(p)}
        menu={fileMenu}
      >
        {#snippet toolbar()}
          <Button size="sm" icon="refresh" onclick={() => void loadFiles()}>Refresh</Button>
          {#if canWriteFiles}
            <Button size="sm" icon="plus" onclick={() => (newFileOpen = true)}>New file</Button>
          {/if}
        {/snippet}
      </FileBrowser>
    {:else if tab === 'startup' && server}
      <div class="sd-startup">
        <Card title="Startup command" description="Variables are filled in when the container starts.">
          <pre class="sd-cmd u-mono">{startupCommand || 'The template has no startup command.'}</pre>
        </Card>
        <Card title="Variables" description="Set by the template; changes apply on the next start.">
          <KeyValueEditor bind:rows={variables} keyLabel="Variable" valueLabel="Value" disabled={!canEditConfig} />
        </Card>
        <Card title="Placement" description="Which node the server runs on.">
          <div class="sd-grid-2">
            <Select bind:value={preferredNode} label="Node" options={nodeOptions} disabled={!canEditConfig} />
            <Select
              value={schedulingMode}
              label="Rule"
              disabled={!canEditConfig}
              options={[
                { value: 'preferred', label: 'Prefer this node' },
                { value: 'pinned', label: 'Only this node' }
              ]}
              onchange={(v) => (schedulingMode = v === 'pinned' ? 'pinned' : 'preferred')}
            />
          </div>
        </Card>
        <Card title="Generated StatefulSet" description="Read-only. What Halcyon sends to Kubernetes.">
          <CodeEditor value={yaml} language="yaml" readonly height="280px" label="Rendered Kubernetes YAML" />
        </Card>
        {#if canEditConfig && startupDirty}
          <div class="sd-savebar" role="status">
            <span>You have unsaved changes.</span>
            <Button size="sm" variant="ghost" disabled={!startupDirty} onclick={() => server && resetStartup(server)}>Discard</Button>
            <Button size="sm" variant="primary" disabled={!startupDirty} loading={savingStartup} onclick={() => void saveStartup()}>Save</Button>
          </div>
        {/if}
      </div>
    {:else if tab === 'network' && server}
      <Table columns={portColumns} rows={server.ports} rowKey={(p) => p.id}>
        {#snippet empty()}This server exposes no ports.{/snippet}
      </Table>
    {:else if tab === 'users'}
      <div class="sd-users-head">
        <p class="u-muted">The owner ({server?.ownerName ?? '—'}) can do everything. Give other people only what they need.</p>
        {#if canShare}<Button size="sm" variant="primary" icon="plus" onclick={() => editGrant(null)}>Add user or group</Button>{/if}
      </div>
      <Table columns={grantColumns} rows={grants} rowKey={(g) => g.id}>
        {#snippet rowActions(g)}
          {#if canShare}<Button size="sm" variant="ghost" onclick={() => void revoke(g)}>Remove</Button>{/if}
        {/snippet}
        {#snippet empty()}
          <EmptyState title="Only the owner has access" description="Add a friend or an Authentik group to share this server." />
        {/snippet}
      </Table>
    {:else if tab === 'settings' && server}
      <div class="sd-startup">
        <Card title="Server name">
          <form class="sd-inline" onsubmit={saveName}>
            <Input bind:value={rename} label="Name" />
            <Button type="submit" disabled={!canEditConfig || !rename.trim() || rename.trim() === server.name}>Save</Button>
          </form>
        </Card>
        <Card title="Details">
          <KeyValue
            items={[
              { label: 'Server ID', value: server.id, mono: true, copy: true },
              { label: 'Runtime', value: server.runtime, mono: true },
              { label: 'Namespace', value: server.k8sNamespace, mono: true },
              { label: 'Volume', value: `${server.storageSizeGi} GiB on ${server.storageClass}` },
              { label: 'Limits', value: `${server.resourceLimits.cpuLimit} CPU, ${server.resourceLimits.memoryLimit} memory`, mono: true },
              { label: 'Created', value: new Date(server.createdAt).toLocaleString() }
            ]}
          />
        </Card>
        <Card title="Delete server" description="Removes the pod, its volume with all files, and the ports. This cannot be undone.">
          <div><Button variant="danger" disabled={!canDelete} onclick={() => (confirm = 'delete')}>Delete {server.name}</Button></div>
        </Card>
      </div>
    {/if}
  </div>
</div>

<Drawer
  open={Boolean(editing)}
  title={editing?.path ?? ''}
  description={editing && editing.content !== editing.original ? 'Unsaved changes · Ctrl+S saves' : 'Ctrl+S saves'}
  width="min(900px, 92vw)"
  onclose={() => (editing = null)}
>
  {#if editing}
    <CodeEditor bind:value={editing.content} language={languageOf(editing.path)} readonly={!canWriteFiles} height="calc(100vh - 200px)" label={editing.path} onsave={() => void saveFile()} />
  {/if}
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (editing = null)}>Close</Button>
    <Button variant="primary" disabled={!canWriteFiles || !editing || editing.content === editing.original} onclick={() => void saveFile()}>Save</Button>
  {/snippet}
</Drawer>

<Drawer open={newFileOpen} title="New file" description={`In ${path}`} width="420px" onclose={() => (newFileOpen = false)}>
  <form id="new-file" onsubmit={createFile}><Input bind:value={newFileName} label="File name" placeholder="config.yml" mono /></form>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (newFileOpen = false)}>Cancel</Button>
    <Button variant="primary" type="submit" form="new-file" disabled={!newFileName.trim()}>Create</Button>
  {/snippet}
</Drawer>

<Drawer open={grantDrawer} title="Server access" description="What this person or group may do on this server." width="460px" onclose={() => (grantDrawer = false)}>
  <div class="sd-grant">
    <Select
      label="Give access to"
      value={grantType}
      options={[
        { value: 'user', label: 'A user' },
        { value: 'group', label: 'An Authentik group' }
      ]}
      onchange={(v) => {
        grantType = v === 'group' ? 'group' : 'user';
        grantTarget = '';
      }}
    />
    <Select
      label={grantType === 'user' ? 'User' : 'Group'}
      bind:value={grantTarget}
      placeholder="Choose…"
      options={grantType === 'user' ? users.map((u) => ({ value: u.id, label: u.displayName ?? u.username })) : groups.map((g) => ({ value: g.id, label: g.authentikGroupName }))}
    />
    {#each GRANT_GROUPS as group (group.title)}
      <fieldset class="sd-perm">
        <legend>{group.title}</legend>
        {#each group.perms as p (p.key)}
          <Checkbox
            label={p.label}
            checked={grantPerms.includes(p.key)}
            onchange={(on) => (grantPerms = on ? [...grantPerms, p.key] : grantPerms.filter((x) => x !== p.key))}
          />
        {/each}
      </fieldset>
    {/each}
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (grantDrawer = false)}>Cancel</Button>
    <Button variant="primary" disabled={!grantTarget || grantPerms.length === 0} loading={savingGrant} onclick={() => void saveGrant()}>Save access</Button>
  {/snippet}
</Drawer>

<ConfirmDialog
  open={confirm === 'kill'}
  title={`Kill ${server?.name ?? 'server'}?`}
  description="Stops the container at once, without saving. Use Stop unless the server hangs."
  confirmLabel="Kill"
  tone="danger"
  onclose={() => (confirm = null)}
  onconfirm={() => void power('kill')}
/>
<ConfirmDialog
  open={confirm === 'delete'}
  title={`Delete ${server?.name ?? 'server'}?`}
  description="The pod, the volume with every file, and the ports are removed for good."
  confirmLabel="Delete server"
  tone="danger"
  onclose={() => (confirm = null)}
  onconfirm={deleteServer}
/>
<ConfirmDialog
  open={Boolean(deleteTarget)}
  title={`Delete ${deleteTarget ?? ''}?`}
  description="The file or folder is removed from the server volume."
  confirmLabel="Delete"
  tone="danger"
  onclose={() => (deleteTarget = null)}
  onconfirm={deleteFile}
/>

<style>
  .sd-head { display: flex; flex-direction: column; gap: var(--space-2); padding: var(--space-6) var(--space-6) 0; }
  .sd-crumbs { display: flex; gap: var(--space-2); font-size: 13px; color: var(--ink-muted); }
  .sd-crumbs a { color: inherit; text-decoration: none; }
  .sd-crumbs a:hover { color: var(--ink); }
  .sd-title-row { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--space-3); }
  .sd-title { display: flex; align-items: center; gap: var(--space-3); }
  .sd-title h1 { margin: 0; font-size: 22px; font-weight: 600; }
  .sd-power { display: flex; gap: var(--space-2); }
  .sd-sub { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-4); font-size: 13px; margin-bottom: var(--space-2); }
  .sd-body { padding: var(--space-4) var(--space-6) var(--space-8); display: flex; flex-direction: column; gap: var(--space-4); }
  .sd-console { display: grid; grid-template-columns: minmax(0, 1fr) 260px; gap: var(--space-4); align-items: start; }
  .sd-side { display: flex; flex-direction: column; border: 1px solid var(--line); border-radius: var(--radius-md); background: var(--bg-100); }
  .sd-stat { display: flex; flex-direction: column; gap: 2px; padding: var(--space-3) var(--space-4); border-bottom: 1px solid var(--line); }
  .sd-stat:last-child { border-bottom: 0; }
  .sd-stat-label { font-size: 12px; color: var(--ink-muted); }
  .sd-stat-value { font-family: var(--font-figure); font-size: 18px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .sd-stat-sub { font-size: 12px; }
  .sd-startup { display: flex; flex-direction: column; gap: var(--space-4); max-width: 960px; }
  .sd-cmd { margin: 0; padding: var(--space-3); border-radius: var(--radius-sm); background: var(--bg-200); white-space: pre-wrap; word-break: break-all; font-size: 13px; }
  .sd-grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-3); }
  .sd-savebar { position: sticky; bottom: var(--space-4); display: flex; align-items: center; gap: var(--space-2); padding: var(--space-3) var(--space-4); border: 1px solid var(--line); border-radius: var(--radius-md); background: var(--bg-100); box-shadow: var(--shadow-pop); }
  .sd-savebar span { flex: 1; font-size: 13px; }
  .sd-users-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--space-3); }
  .sd-users-head p { margin: 0; }
  .sd-link { display: flex; flex-direction: column; align-items: flex-start; padding: 0; border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; }
  .sd-link:disabled { cursor: default; }
  .sd-link span { font-size: 12px; }
  .sd-inline { display: flex; align-items: flex-end; gap: var(--space-3); max-width: 520px; }
  .sd-inline :global(> :first-child) { flex: 1; }
  .sd-grant { display: flex; flex-direction: column; gap: var(--space-4); }
  .sd-perm { display: flex; flex-direction: column; gap: var(--space-2); margin: 0; padding: var(--space-3) 0 0; border: 0; border-top: 1px solid var(--line); }
  .sd-perm legend { padding: 0 var(--space-2) 0 0; font-size: 13px; font-weight: 600; }
  @media (max-width: 960px) {
    .sd-console { grid-template-columns: 1fr; }
    .sd-grid-2 { grid-template-columns: 1fr; }
  }
</style>
