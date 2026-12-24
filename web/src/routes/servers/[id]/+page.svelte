<script lang="ts">
  import { pollVisible } from '$lib/poll.js';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Breadcrumbs,
    Button,
    RefreshButton,
    Callout,
    CodeEditor,
    CronInput,
    describeCron,
    formatBytes,
    ConfirmDialog,
    CopyValue,
    Drawer,
    EmptyState,
    FileBrowser,
    FilterBar,
    applyFilters,
    type ActiveFilter,
    Input,
    KeyValue,
    KeyValueEditor,
    NumberInput,
    Card,
    PageLayout,
    Progress,
    ResourceAccess,
    Section,
    Select,
    SettingRow,
    Sparkline,
    Status,
    StickySaveBar,
    Switch,
    Table,
    Tabs,
    Terminal,
    errorMessage,
    pushToast,
    type AccessGrantPayload,
    type AccessGrantRow,
    type AccessRolePreset,
    type FileEntry as KitFileEntry,
    type KeyValueRow,
    type MenuItem,
    type PermissionDef,
    type TabItem,
    type TableColumn,
    Icon
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { downloadServerFileUrl, openConsole, uploadServerFile } from '$lib/api/halcyon.js';
  import { getNodes, hasPerm, isAdmin } from '$lib/state/session.svelte.js';
  import ServerBanner from '$lib/components/ServerBanner.svelte';
  import ServerAddress from '$lib/components/ServerAddress.svelte';
  import { BLOCKER_TEXT, parseScheduling, schedulingShort } from '$lib/scheduling.js';
  import { principalOptions } from '$lib/principals.js';
  import { STATUS_WORD, type DnsInfo } from '$lib/types/halcyon.js';
  import {
    bytesOf,
    coresOf,
    formatCores,
    formatMemory,
    formatMi,
    formatUptime,
    isTransitioning,
    parseCpuMillicores,
    parseMemoryBytes,
    primaryAddress,
    statsView,
    statusTone,
    type AuditLogRecord,
    type BackupRecord,
    type ModEntry,
    type ScheduleRecord,
    type FileEntry,
    type Group,
    type LoadBalancer,
    type Server,
    type ServerPort,
    type ServerRole,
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
    role?: ServerRole;
    permissions: string[];
  }

  const ROLE_OPTIONS: { value: ServerRole; label: string }[] = [
    { value: 'viewer', label: 'Viewer' },
    { value: 'operator', label: 'Admin' },
    { value: 'co_owner', label: 'Co-Owner' },
    { value: 'custom', label: 'Custom' }
  ];
  const ROLE_LABELS: Record<ServerRole, string> = {
    viewer: 'Viewer (read-only)',
    operator: 'Admin (operator)',
    co_owner: 'Co-Owner (superuser)',
    custom: 'Custom'
  };
  const ROLE_DESCRIPTIONS: Record<ServerRole, string> = {
    viewer: 'Read-only access: view status, live console logs, and browse files.',
    operator: 'Day-to-day server administration: power, console commands, files, backups, schedules, mods, and settings.',
    co_owner: 'Full server superuser: all operator controls plus deleting the server and managing user/group access.',
    custom: 'Choose individual permissions manually below.'
  };

  const GRANT_GROUPS: { title: string; perms: { key: string; label: string }[] }[] = [
    { title: 'Server', perms: [{ key: 'server.view', label: 'See the server' }, { key: 'server.power', label: 'Start, stop and restart' }] },
    { title: 'Console', perms: [{ key: 'server.console.read', label: 'Read the console' }, { key: 'server.console.write', label: 'Send commands' }] },
    { title: 'Files', perms: [{ key: 'server.files.read', label: 'Browse and download' }, { key: 'server.files.write', label: 'Edit, upload and delete' }] },
    { title: 'Configuration', perms: [{ key: 'server.config.edit', label: 'Change startup variables, ports and node' }] },
    {
      title: 'Upkeep',
      perms: [
        { key: 'server.backups.manage', label: 'Make and delete backups' },
        { key: 'server.schedules.manage', label: 'Plan automatic tasks' },
        { key: 'server.mods.manage', label: 'Add and remove mods' }
      ]
    }
  ];
  const ALL_PERMS = GRANT_GROUPS.flatMap((g) => g.perms);

  const serverId = $derived(String(page.params.id ?? ''));
  let server = $state<Server | null>(null);
  let bannerPicker = $state<HTMLInputElement>();
  let savingBanner = $state(false);

  async function saveBanner(file: File | null) {
    if (!canEditConfig || savingBanner) return;
    const id = serverId;
    savingBanner = true;
    try {
      let image = '';
      if (file) {
        if (!['image/png', 'image/jpeg', 'image/webp'].includes(file.type) || file.size > 12 * 1024 * 1024)
          throw new Error('Choose a PNG, JPEG or WebP file under 12 MB.');
        const bitmap = await createImageBitmap(file);
        const canvas = document.createElement('canvas');
        const scale = Math.min(1, 1920 / bitmap.width, 1080 / bitmap.height);
        canvas.width = Math.max(1, Math.round(bitmap.width * scale));
        canvas.height = Math.max(1, Math.round(bitmap.height * scale));
        canvas.getContext('2d')!.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
        bitmap.close();
        for (const quality of [0.88, 0.75, 0.55, 0.36]) {
          const data = canvas.toDataURL('image/webp', quality);
          if (!data.startsWith('data:image/webp;base64,')) throw new Error('WebP export is unavailable in this browser.');
          image = data.split(',')[1]!;
          if (image.length <= 873812) break;
        }
        if (image.length > 873812) throw new Error('Please choose a smaller image.');
      }
      const revision = await api.put<string | null>('/servers/' + id + '/banner', { image });
      if (server?.id === id) server.bannerRevision = revision;
      try { localStorage.removeItem('halcyon:banner:' + id); } catch { /* Storage disabled */ }
      pushToast({ title: file ? 'Server banner saved' : 'Default banner restored', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not update banner', description: errorMessage(err), tone: 'danger' });
    } finally { savingBanner = false; }
  }
  let template = $state<TemplateRecord | null>(null);
  const nodes = $derived(getNodes());
  let error = $state<string | null>(null);
  let confirm = $state<'kill' | 'delete' | 'reinstall' | null>(null);
  let grants = $state<Grant[]>([]);

  function hasServerPerm(perm: string): boolean {
    return Boolean(server?.myPermissions?.includes(perm));
  }
  const canPower = $derived(hasServerPerm('server.power'));
  const canDelete = $derived(hasServerPerm('server.delete'));
  const canEditConfig = $derived(hasServerPerm('server.config.edit'));
  const canReadFiles = $derived(hasServerPerm('server.files.read'));
  const canWriteFiles = $derived(hasServerPerm('server.files.write'));
  const canBackups = $derived(hasServerPerm('server.backups.manage'));
  const canSchedules = $derived(hasServerPerm('server.schedules.manage'));
  const canMods = $derived(hasServerPerm('server.mods.manage'));
  const canConsoleRead = $derived(hasServerPerm('server.console.read'));
  const canConsole = $derived(hasServerPerm('server.console.write'));
  const canShare = $derived(Boolean(server?.canManageAccess));
  const canSelectNode = $derived(hasPerm('node.select'));

  // --- Tabs: ?tab= keeps the place on reload and makes tabs linkable ---------------
  const tab = $derived(page.url.searchParams.get('tab') ?? 'console');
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

  let dnsInfo = $state<DnsInfo | null>(null);
  let loadBalancers = $state<LoadBalancer[]>([]);
  $effect(() => {
    void api.get<DnsInfo>('/dns').then((d) => (dnsInfo = d.enabled ? d : null)).catch(() => (dnsInfo = null));
    void api.get<LoadBalancer[]>('/load-balancers').then((lbs) => (loadBalancers = lbs)).catch(() => (loadBalancers = []));
  });

  $effect(() => {
    const id = serverId;
    let active = true;
    error = null;
    server = null;
    template = null;
    stats = null;
    rename = '';
    grants = [];
    backups = [];
    schedules = [];
    mods = [];
    entries = [];
    editing = null;
    cpuHistory = [];
    memHistory = [];
    const stop = pollVisible(async () => {
      try {
        const next = await api.get<Server>(`/servers/${id}`);
        if (!active) return;
        const first = !server;
        server = next;
        if (first) resetStartup(next);
        error = null;
        if (next.status === 'stopped') {
          stats = null;
          return;
        }
      } catch (err) {
        if (active) error = errorMessage(err);
        return;
      }

      try {
        const sample = await api.get<ServerStats>(`/servers/${id}/stats`);
        if (!active || !server || server.status === 'stopped') return;
        stats = sample;
        const v = statsView(server, sample);
        if (v.cpuPct !== null) cpuHistory = [...cpuHistory, v.cpuPct].slice(-40);
        if (v.memoryMi !== null) memHistory = [...memHistory, v.memoryMi].slice(-40);
      } catch {
        if (active) stats = null;
      }
    }, 3000);
    return () => {
      active = false;
      stop();
    };
  });

  $effect(() => {
    const slug = server?.templateSlug;
    if (!slug || template?.slug === slug) return;
    void api
      .get<TemplateRecord[]>('/templates')
      .then((list) => {
        if (server?.templateSlug !== slug) return;
        template = list.find((t) => t.slug === slug) ?? null;
        if (server) resetStartup(server);
      })
      .catch(() => {});
  });

  async function power(action: Power): Promise<void> {
    try {
      server = await api.post<Server>(`/servers/${serverId}/power`, { action });
      pushToast({ title: `${server.name}: ${action}`, tone: 'info' });
      if ((action === 'start' || action === 'restart') && canConsoleRead && (!socket || socket.readyState !== WebSocket.OPEN)) {
        connect(false);
      }
    } catch (err) {
      pushToast({ title: 'Power action failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      confirm = null;
    }
  }

  const running = $derived(server ? server.status !== 'stopped' : false);
  const stopping = $derived(server?.status === 'stopping');
  const live = $derived(server ? statsView(server, stats) : null);
  /** "4000m" -> "4", "1500m" -> "1.5": people think in cores, not millicores. */
  const cpuCores = $derived.by(() => {
    const m = server ? parseCpuMillicores(server.resourceLimits.cpuLimit) : 0;
    return m > 0 ? String(Math.round(m / 100) / 10) : 'n/a';
  });
  const memLimit = $derived(server ? formatMi(parseMemoryBytes(server.resourceLimits.memoryLimit) / 1024 ** 2) : 'n/a');

  async function reinstall(): Promise<void> {
    try {
      server = await api.post<Server>(`/servers/${serverId}/reinstall`, {});
      pushToast({ title: 'Reinstall started', description: 'Files from the template are set up again; the volume stays.', tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Reinstall failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      confirm = null;
    }
  }
  const address = $derived(server ? primaryAddress(server) : null);

  // --- Console --------------------------------------------------------------------------
  let lines = $state<string[]>([]);
  let partialLine = $state('');
  /** Halcyon's own notices ("[halcyon] log stream ended.") render as a dim divider, not as game output. */
  const notice = (l: string) => {
    if (!l.startsWith('[halcyon] ')) return l;
    let text = l.slice(10).replace(/\.$/, '');
    // "console offline: workload not ready: 0/1 nodes are available: 1 Insufficient cpu. ..."
    const sched = parseScheduling(text);
    if (sched) text = schedulingShort(sched);
    return `\x1b[2m── ${text} ──\x1b[0m`;
  };
  const consoleLines = $derived((partialLine ? [...lines, partialLine] : lines).map(notice));
  let history = $state<string[]>([]);
  let socket: WebSocket | null = null;
  let connected = $state(false);
  let lineBuffer = '';
  let connGen = 0;
  let reconnectTimer: ReturnType<typeof setTimeout> | undefined;
  let reconnectAttempt = 0;
  let connectedTarget = '';
  /** After a reconnect the server replays its recent log tail: the first chunk replaces what we show. */
  let replaceOnNext = false;

  function appendChunk(chunk: string): void {
    if (replaceOnNext) {
      replaceOnNext = false;
      lines = [];
      lineBuffer = '';
    }
    lineBuffer += chunk;
    const parts = lineBuffer.split('\n');
    lineBuffer = parts.pop() ?? '';
    if (parts.length > 0) {
      const cleaned = parts.map((p) => p.replace(/\r$/, ''));
      lines = [...lines, ...cleaned].slice(-2000);
    }
    partialLine = lineBuffer.replace(/\r$/, '');
  }

  function flushLineBuffer(): void {
    if (!lineBuffer) return;
    lines = [...lines, lineBuffer.replace(/\r$/, '')].slice(-2000);
    lineBuffer = '';
    partialLine = '';
  }

  function disconnectConsole(): void {
    connGen++;
    clearTimeout(reconnectTimer);
    reconnectTimer = undefined;
    socket?.close();
    socket = null;
    connected = false;
    connectedTarget = '';
  }

  function connect(clearLines = true): void {
    if (!canConsoleRead) return;
    const gen = ++connGen;
    clearTimeout(reconnectTimer);
    reconnectTimer = undefined;
    socket?.close();
    if (clearLines) {
      lines = [];
      lineBuffer = '';
      partialLine = '';
    }
    replaceOnNext = !clearLines && lines.length > 0;
    connectedTarget = serverId;
    const ws = openConsole(serverId);
    ws.onopen = () => {
      if (gen !== connGen) return;
      connected = true;
      reconnectAttempt = 0;
    };
    ws.onmessage = (ev) => {
      if (gen !== connGen) return;
      appendChunk(String(ev.data));
    };
    ws.onerror = () => {
      if (gen !== connGen) return;
      connected = false;
    };
    ws.onclose = () => {
      if (gen !== connGen) return;
      flushLineBuffer();
      connected = false;
      const delay = Math.min(10_000, 1000 * 2 ** Math.min(reconnectAttempt, 4));
      reconnectAttempt++;
      reconnectTimer = setTimeout(() => {
        if (gen === connGen && canConsoleRead) connect(false);
      }, delay);
    };
    socket = ws;
  }

  $effect(() => {
    const id = serverId;
    const readable = canConsoleRead;
    if (!readable) {
      disconnectConsole();
      return;
    }
    if (connectedTarget !== id || !socket) {
      connect(true);
    }
  });

  $effect(() => () => disconnectConsole());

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
  let deleteTargets = $state<string[]>([]);
  let newFileName = $state('');
  let newEntry = $state<'file' | 'dir' | null>(null);
  let selectedFiles = $state<string[]>([]);
  let renameFrom = $state<string | null>(null);
  let renameTo = $state('');
  let compressOpen = $state(false);
  let compressName = $state('archive.tar.gz');
  let uploadInput = $state<HTMLInputElement | null>(null);

  const rel = (p: string) => p.replace(/^\/+/, '').replace(/\/+$/, '');
  const inFolder = (name: string) => rel((path.endsWith('/') ? path : path + '/') + name);
  const isArchive = (n: string) => /\.(zip|tar|tar\.gz|tgz)$/i.test(n);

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
      selectedFiles = [];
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

  async function deleteFiles(): Promise<void> {
    const targets = deleteTargets;
    try {
      for (const p of targets) await api.delete(`/servers/${serverId}/files?path=${encodeURIComponent(rel(p))}`);
      pushToast({ title: targets.length === 1 ? 'Deleted' : `Deleted ${targets.length} items`, description: targets.length === 1 ? targets[0] : undefined, tone: 'info' });
      await loadFiles();
    } catch (err) {
      pushToast({ title: 'Delete failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      deleteTargets = [];
    }
  }

  async function createEntry(ev: Event): Promise<void> {
    ev.preventDefault();
    const name = newFileName.trim().replace(/^\/+/, '');
    if (!name || !newEntry) return;
    try {
      if (newEntry === 'dir') {
        await api.post(`/servers/${serverId}/files/mkdir`, { path: inFolder(name) });
        pushToast({ title: `Folder ${name} created`, tone: 'success' });
        await loadFiles();
      } else {
        editing = { path: (path.endsWith('/') ? path : path + '/') + name, content: '', original: '\u0000' };
      }
      newEntry = null;
      newFileName = '';
    } catch (err) {
      pushToast({ title: 'Could not create it', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function submitRename(ev: Event): Promise<void> {
    ev.preventDefault();
    const to = renameTo.trim();
    if (!renameFrom || !to) return;
    try {
      await api.post(`/servers/${serverId}/files/rename`, { from: rel(renameFrom), to: inFolder(to) });
      pushToast({ title: `Renamed to ${to}`, tone: 'success' });
      renameFrom = null;
      await loadFiles();
    } catch (err) {
      pushToast({ title: 'Rename failed', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function upload(list: File[]): Promise<void> {
    if (!canWriteFiles || !list.length) return;
    try {
      for (const f of list) await uploadServerFile(serverId, inFolder(f.name), f);
      pushToast({ title: list.length === 1 ? `Uploaded ${list[0]!.name}` : `Uploaded ${list.length} files`, tone: 'success' });
      await loadFiles();
    } catch (err) {
      pushToast({ title: 'Upload failed', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function extract(name: string): Promise<void> {
    try {
      await api.post(`/servers/${serverId}/files/extract`, { archive: inFolder(name), dest: rel(path) });
      pushToast({ title: `Unpacked ${name}`, tone: 'success' });
      await loadFiles();
    } catch (err) {
      pushToast({ title: 'Could not unpack it', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function compress(ev: Event): Promise<void> {
    ev.preventDefault();
    if (!selectedFiles.length || !compressName.trim()) return;
    try {
      await api.post(`/servers/${serverId}/files/compress`, { paths: selectedFiles.map(inFolder), dest: inFolder(compressName.trim()) });
      compressOpen = false;
      pushToast({ title: 'Archive created', description: compressName.trim(), tone: 'success' });
      await loadFiles();
    } catch (err) {
      pushToast({ title: 'Could not pack them', description: errorMessage(err), tone: 'danger' });
    }
  }

  function fileMenu(e: KitFileEntry): MenuItem[] {
    const full = (path.endsWith('/') ? path : path + '/') + e.name;
    return [
      e.dir ? { label: 'Open folder', onSelect: () => void loadFiles(full) } : { label: 'Edit', onSelect: () => void openFile(full) },
      ...(e.dir ? [] : [{ label: 'Download', onSelect: () => void window.open(downloadServerFileUrl(serverId, rel(full)), '_blank') }]),
      ...(!e.dir && isArchive(e.name) && canWriteFiles ? [{ label: 'Unpack here', onSelect: () => void extract(e.name) }] : []),
      { label: 'Copy path', onSelect: () => void navigator.clipboard?.writeText(full) },
      { separator: true },
      { label: 'Rename', disabled: !canWriteFiles, onSelect: () => ((renameFrom = full), (renameTo = e.name)) },
      { label: 'Delete', danger: true, disabled: !canWriteFiles, onSelect: () => (deleteTargets = [full]) }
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
    if (tab === 'files' && server && canReadFiles && running) {
      void loadFiles('/');
    } else if (tab === 'files' && server && !running) {
      filesError = null;
      entries = [];
    }
  });

  const javaOf = (img: string): number | null => Number(/java_(\d+)/.exec(img)?.[1]) || null;

  // --- Startup ---------------------------------------------------------------------------
  let variables = $state<KeyValueRow[]>([]);
  let lockedVariables = $state<{ label: string; value: string; mono: boolean }[]>([]);
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let image = $state('');
  let yaml = $state('');
  let savingStartup = $state(false);

  function resetStartup(s: Server): void {
    const defs = template?.spec.spec.variables ?? [];
    const known = new Set(defs.map((d) => d.key));
    const admin = isAdmin();
    const editableDefs = admin ? defs : defs.filter((d) => d.userEditable !== false);
    const lockedDefs = admin ? [] : defs.filter((d) => d.userEditable === false);
    const extraEntries = Object.entries(s.envVars).filter(([k]) => !known.has(k));

    variables = [
      ...editableDefs.map((d) => ({
        key: d.key,
        value: s.envVars[d.key] ?? d.default,
        fixedKey: true,
        secret: /PASS|TOKEN|SECRET/.test(d.key),
        description: `${d.label}. ${d.description}`
      })),
      ...(admin
        ? extraEntries.map(([key, value]) => ({
            key,
            value,
            secret: /PASS|TOKEN|SECRET/.test(key)
          }))
        : [])
    ];
    lockedVariables = [
      ...lockedDefs.map((d) => ({
        label: d.key,
        value: /PASS|TOKEN|SECRET/.test(d.key) ? '••••' : (s.envVars[d.key] ?? d.default),
        mono: true
      })),
      ...(!admin
        ? extraEntries.map(([key, value]) => ({
            label: key,
            value: /PASS|TOKEN|SECRET/.test(key) ? '••••' : value,
            mono: true
          }))
        : [])
    ];
    preferredNode = s.preferredNode ?? '';
    schedulingMode = s.schedulingMode;
    image = currentImage;
  }

  /** What the container runs now, and what the template allows instead, e.g. other Java versions. */
  const currentImage = $derived(server?.image || template?.spec.spec.image.default || '');
  const imageOptions = $derived.by(() => {
    const img = template?.spec.spec.image;
    const label = (x: string) => {
      const java = javaOf(x);
      return java ? `Java ${java}` : (x.split('/').pop() ?? x);
    };
    const options = [...new Set([img?.default, ...(img?.alternatives ?? [])])].filter((x): x is string => Boolean(x)).map((value) => ({ value, label: label(value) }));
    // An older image of this server stays selectable next to the template's own.
    if (currentImage && !options.some((o) => o.value === currentImage)) options.unshift({ value: currentImage, label: `${label(currentImage)} (current)` });
    return options;
  });

  /** The game needs a newer Java than the server has: Java says so with class file versions. */
  const javaProblem = $derived.by(() => {
    for (let i = lines.length - 1; i >= 0; i--) {
      const m = /class file version (\d+)\.\d+\).*up to (\d+)\.\d+/.exec(lines[i]!);
      if (!m) continue;
      const needs = Number(m[1]) - 44;
      if ((javaOf(currentImage) ?? 0) >= needs) return null;
      const fix = imageOptions.map((o) => ({ ...o, java: javaOf(o.value) ?? 0 })).filter((o) => o.java >= needs).sort((a, b) => a.java - b.java)[0];
      return { needs, has: Number(m[2]) - 44, fix };
    }
    return null;
  });
  let fixingJava = $state(false);
  async function fixJava(): Promise<void> {
    if (!javaProblem?.fix) return;
    fixingJava = true;
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, { image: javaProblem.fix.value });
      resetStartup(server);
      if (running && canPower) await power('restart');
      else pushToast({ title: 'Java version changed', description: 'It applies on the next start.', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Java version not changed', description: errorMessage(err), tone: 'danger' });
    } finally {
      fixingJava = false;
    }
  }

  const startupCommand = $derived.by(() => {
    const cmd = template?.spec.spec.startup.command ?? '';
    const env: Record<string, string> = {
      ...(server?.envVars ?? {}),
      ...Object.fromEntries(variables.map((v) => [v.key, v.secret ? '••••' : v.value]))
    };
    const memMi = server ? Math.max(1, Math.floor(parseMemoryBytes(server.resourceLimits.memoryLimit) / (1024 * 1024))) : 0;
    return cmd.replace(/\{\{(\w+)\}\}/g, (_, k: string) => env[k] ?? (k === 'SERVER_MEMORY' ? String(memMi) : `{{${k}}}`));
  });

  const startupDirty = $derived.by(() => {
    if (!server) return false;
    if (image !== currentImage) return true;
    if (canSelectNode && (preferredNode !== (server.preferredNode ?? '') || schedulingMode !== server.schedulingMode)) {
      return true;
    }
    const editedMap = Object.fromEntries(variables.filter((v) => v.key).map((v) => [v.key, v.value]));
    if (isAdmin()) {
      return JSON.stringify(editedMap) !== JSON.stringify(server.envVars);
    }
    const defs = template?.spec.spec.variables ?? [];
    for (const row of variables) {
      const def = defs.find((d) => d.key === row.key);
      const current = server.envVars[row.key] ?? def?.default ?? '';
      if (row.value !== current) return true;
    }
    return false;
  });

  async function saveStartup(): Promise<void> {
    savingStartup = true;
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, {
        ...(canSelectNode ? { preferredNode, schedulingMode } : {}),
        ...(image !== currentImage ? { image } : {}),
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

  const SHARE_PERM_DEFS: PermissionDef[] = [
    { key: 'server.view', label: 'See the server', description: 'View status, metrics, and ports', domain: 'Server', access: 'read' },
    { key: 'server.power', label: 'Start, stop and restart', description: 'Control server power state', domain: 'Server', access: 'manage' },
    { key: 'server.console.read', label: 'Read the console', description: 'Stream live server output', domain: 'Console', access: 'read' },
    { key: 'server.console.write', label: 'Send commands', description: 'Run console commands', domain: 'Console', access: 'write' },
    { key: 'server.files.read', label: 'Browse and download', description: 'List directories and download files', domain: 'Files', access: 'read' },
    { key: 'server.files.write', label: 'Edit, upload and delete', description: 'Modify, upload, and delete files', domain: 'Files', access: 'write' },
    { key: 'server.config.edit', label: 'Change startup variables, ports and node', description: 'Update runtime config and placement', domain: 'Configuration', access: 'manage' },
    { key: 'server.backups.manage', label: 'Make and delete backups', description: 'Create and remove backups', domain: 'Upkeep', access: 'manage' },
    { key: 'server.schedules.manage', label: 'Plan automatic tasks', description: 'Create and edit scheduled tasks', domain: 'Upkeep', access: 'manage' },
    { key: 'server.mods.manage', label: 'Add and remove mods', description: 'Install or remove mods and plugins', domain: 'Upkeep', access: 'manage' }
  ];

  const availableSharePerms = $derived(
    SHARE_PERM_DEFS.filter((p) => isAdmin() || hasPerm(p.key))
  );

  const sharePrincipals = $derived(principalOptions(users, groups));

  const shareRolePresets: AccessRolePreset[] = [
    {
      id: 'viewer',
      label: 'Viewer',
      description: ROLE_DESCRIPTIONS.viewer,
      permissions: ['server.view', 'server.console.read', 'server.files.read']
    },
    {
      id: 'operator',
      label: 'Admin',
      description: ROLE_DESCRIPTIONS.operator,
      permissions: SHARE_PERM_DEFS.map((p) => p.key)
    },
    {
      id: 'co_owner',
      label: 'Co-Owner',
      description: ROLE_DESCRIPTIONS.co_owner,
      permissions: SHARE_PERM_DEFS.map((p) => p.key)
    },
    {
      id: 'custom',
      label: 'Custom',
      description: ROLE_DESCRIPTIONS.custom,
      permissions: [],
      isCustom: true
    }
  ];

  const grantRows = $derived<AccessGrantRow[]>(
    grants.map((g) => {
      const r = g.role ?? 'custom';
      const roleLabel = r !== 'custom' ? ROLE_LABELS[r] : 'Custom';
      const summary =
        r !== 'custom'
          ? ROLE_DESCRIPTIONS[r]
          : ALL_PERMS.filter((p) => g.permissions.includes(p.key))
              .map((p) => p.label.toLowerCase())
              .join(', ') || 'Custom permissions';
      return {
        id: g.id,
        kind: g.principalType,
        principalId: g.principalId,
        label: g.principalName,
        roleId: r,
        roleLabel,
        summary,
        permissions: g.permissions
      };
    })
  );

  async function loadGrants(): Promise<void> {
    try {
      grants = await api.get<Grant[]>(`/servers/${serverId}/permissions`);
    } catch {
      grants = [];
    }
    if (!canShare) {
      users = [];
      groups = [];
      return;
    }
    try {
      const targets = await api.get<{ users: UserSummary[]; groups: Group[] }>(`/servers/${serverId}/share-targets`);
      users = targets.users;
      groups = targets.groups;
    } catch {
      users = [];
      groups = [];
    }
  }

  $effect(() => {
    void serverId;
    void canShare;
    void loadGrants();
  });

  async function saveResourceGrant(payload: AccessGrantPayload): Promise<void> {
    const role = (payload.roleId as ServerRole | undefined) ?? 'custom';
    try {
      await api.post(`/servers/${serverId}/permissions`, {
        principalType: payload.kind,
        principalId: payload.principalId,
        role,
        permissions: role === 'custom' ? payload.permissions : []
      });
      await loadGrants();
      pushToast({ title: 'Access saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save access', description: errorMessage(err), tone: 'danger' });
      throw err;
    }
  }

  async function removeResourceGrant(grant: AccessGrantRow): Promise<void> {
    try {
      await api.delete(`/servers/${serverId}/permissions/${grant.id}`);
      grants = grants.filter((x) => x.id !== grant.id);
      pushToast({ title: `Removed ${grant.label}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Could not remove access', description: errorMessage(err), tone: 'danger' });
      throw err;
    }
  }

  const portColumns: TableColumn<ServerPort>[] = [
    { key: 'name', label: 'Name' },
    { key: 'port', label: 'Container port', mono: true, num: true },
    { key: 'protocol', label: 'Protocol', mono: true },
    { key: 'exposure', label: 'Exposure' },
    { key: 'endpoint', label: 'External port', render: endpointCell }
  ];

  // --- Backups ---------------------------------------------------------------------------
  let backups = $state<BackupRecord[]>([]);
  let backupsLoading = $state(false);
  let backupOpen = $state(false);
  let backupName = $state('');
  let creatingBackup = $state(false);
  let deleteBackup = $state<BackupRecord | null>(null);

  async function loadBackups(): Promise<void> {
    if (!canBackups) {
      backups = [];
      return;
    }
    backupsLoading = true;
    try {
      backups = await api.get<BackupRecord[]>(`/servers/${serverId}/backups`);
    } catch {
      backups = [];
    } finally {
      backupsLoading = false;
    }
  }

  async function createBackup(ev: Event): Promise<void> {
    ev.preventDefault();
    creatingBackup = true;
    try {
      const b = await api.post<BackupRecord>(`/servers/${serverId}/backups`, { name: backupName.trim() || undefined });
      backups = [b, ...backups];
      backupOpen = false;
      backupName = '';
      pushToast({ title: 'Backup started', description: b.name, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Backup failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      creatingBackup = false;
    }
  }

  async function removeBackup(): Promise<void> {
    const b = deleteBackup;
    if (!b) return;
    try {
      await api.delete(`/servers/${serverId}/backups/${b.id}`);
      backups = backups.filter((x) => x.id !== b.id);
      pushToast({ title: 'Backup deleted', tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Delete failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      deleteBackup = null;
    }
  }

  const backupColumns: TableColumn<BackupRecord>[] = [
    { key: 'name', label: 'Name', mono: true },
    { key: 'createdAt', label: 'Made', text: (b) => when(b.createdAt) },
    { key: 'sizeBytes', label: 'Size', num: true, mono: true, text: (b) => (b.sizeBytes != null ? formatBytes(b.sizeBytes) : '') },
    { key: 'backend', label: 'Stored in', text: (b) => (b.backend === 'snapshot' || b.snapshotName ? 'Volume snapshot' : b.backend) },
    { key: 'status', label: 'State', render: backupState }
  ];

  // --- Schedules -------------------------------------------------------------------------
  const ACTIONS: { value: ScheduleRecord['action']; label: string }[] = [
    { value: 'backup', label: 'Make a backup' },
    { value: 'restart', label: 'Restart the server' },
    { value: 'start', label: 'Start the server' },
    { value: 'stop', label: 'Stop the server' },
    { value: 'command', label: 'Run a console command' }
  ];
  let schedules = $state<ScheduleRecord[]>([]);
  let scheduleDrawer = $state(false);
  let scheduleId = $state<string | null>(null);
  let schedName = $state('');
  let schedCron = $state('0 4 * * *');
  let schedAction = $state<ScheduleRecord['action']>('backup');
  let schedCommand = $state('');
  let schedEnabled = $state(true);
  let savingSchedule = $state(false);
  let deleteSchedule = $state<ScheduleRecord | null>(null);

  async function loadSchedules(): Promise<void> {
    if (!canSchedules) {
      schedules = [];
      return;
    }
    try {
      schedules = await api.get<ScheduleRecord[]>(`/servers/${serverId}/schedules`);
    } catch {
      schedules = [];
    }
  }

  function editSchedule(sc: ScheduleRecord | null): void {
    scheduleId = sc?.id ?? null;
    schedName = sc?.name ?? '';
    schedCron = sc?.cronExpr ?? '0 4 * * *';
    schedAction = sc?.action ?? 'backup';
    schedCommand = typeof sc?.payload?.command === 'string' ? sc.payload.command : '';
    schedEnabled = sc?.enabled ?? true;
    scheduleDrawer = true;
  }

  async function saveSchedule(): Promise<void> {
    if (!schedName.trim()) return;
    savingSchedule = true;
    const body = { name: schedName.trim(), cronExpr: schedCron.trim(), action: schedAction, payload: schedAction === 'command' ? { command: schedCommand.trim() } : {}, enabled: schedEnabled };
    try {
      if (scheduleId) {
        const u = await api.patch<ScheduleRecord>(`/servers/${serverId}/schedules/${scheduleId}`, body);
        schedules = schedules.map((x) => (x.id === u.id ? u : x));
      } else {
        schedules = [...schedules, await api.post<ScheduleRecord>(`/servers/${serverId}/schedules`, body)];
      }
      scheduleDrawer = false;
      pushToast({ title: 'Schedule saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save the schedule', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingSchedule = false;
    }
  }

  async function toggleSchedule(sc: ScheduleRecord, enabled: boolean): Promise<void> {
    try {
      const u = await api.patch<ScheduleRecord>(`/servers/${serverId}/schedules/${sc.id}`, { enabled });
      schedules = schedules.map((x) => (x.id === u.id ? u : x));
    } catch (err) {
      pushToast({ title: 'Could not change it', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function removeSchedule(): Promise<void> {
    const sc = deleteSchedule;
    if (!sc) return;
    try {
      await api.delete(`/servers/${serverId}/schedules/${sc.id}`);
      schedules = schedules.filter((x) => x.id !== sc.id);
      pushToast({ title: 'Schedule deleted', tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Delete failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      deleteSchedule = null;
    }
  }

  // --- Mods and plugins ------------------------------------------------------------------
  let mods = $state<ModEntry[]>([]);
  let modsLoading = $state(false);
  let deleteMod = $state<ModEntry | null>(null);
  let modInput = $state<HTMLInputElement | null>(null);

  async function loadMods(): Promise<void> {
    if (!running) {
      mods = [];
      return;
    }
    modsLoading = true;
    try {
      mods = await api.get<ModEntry[]>(`/servers/${serverId}/mods`);
    } catch {
      mods = [];
    } finally {
      modsLoading = false;
    }
  }

  async function uploadMods(list: File[]): Promise<void> {
    try {
      for (const f of list) {
        const folder = f.name.endsWith('.jar') && server?.templateSlug.includes('paper') ? 'plugins' : 'mods';
        await uploadServerFile(serverId, `${folder}/${f.name}`, f);
      }
      pushToast({ title: list.length === 1 ? `Added ${list[0]!.name}` : `Added ${list.length} mods`, description: running ? 'Restart the server to load them.' : undefined, tone: 'success' });
      await loadMods();
    } catch (err) {
      pushToast({ title: 'Upload failed', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function removeMod(): Promise<void> {
    const m = deleteMod;
    if (!m) return;
    try {
      await api.delete(`/servers/${serverId}/mods/${encodeURIComponent(m.name)}`);
      mods = mods.filter((x) => x.name !== m.name);
      pushToast({ title: `Removed ${m.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Could not remove it', description: errorMessage(err), tone: 'danger' });
    } finally {
      deleteMod = null;
    }
  }

  const modColumns: TableColumn<ModEntry>[] = [
    { key: 'name', label: 'File', mono: true },
    { key: 'path', label: 'Folder', mono: true, text: (m) => m.path.split('/').slice(0, -1).join('/') || '/' },
    { key: 'size', label: 'Size', num: true, mono: true, text: (m) => formatBytes(m.size) },
    { key: 'modified', label: 'Changed', text: (m) => when(m.modified) }
  ];

  // --- Ports -----------------------------------------------------------------------------
  let portOpen = $state(false);
  let portName = $state('rcon');
  let portNum = $state(25575);
  let portExternal = $state<number | undefined>(undefined);
  let portProto = $state<'TCP' | 'UDP'>('TCP');
  let portExposure = $state<'loadbalancer' | 'nodeport' | 'hostport' | 'internal'>('loadbalancer');
  let savingPort = $state(false);
  let savingLb = $state(false);
  let deletePort = $state<ServerPort | null>(null);

  const serverLb = $derived(
    loadBalancers.find((lb) => lb.id === server?.loadBalancerId)
      ?? loadBalancers.find((lb) => lb.isDefault)
      ?? loadBalancers[0]
      ?? null
  );
  let draftLbId = $state('');
  $effect(() => {
    draftLbId = server?.loadBalancerId ?? serverLb?.id ?? '';
  });
  const lbDirty = $derived(Boolean(server && draftLbId && draftLbId !== (server.loadBalancerId ?? serverLb?.id ?? '')));

  async function saveLoadBalancer(): Promise<void> {
    if (!server || !draftLbId || !lbDirty) return;
    savingLb = true;
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, { loadBalancerId: draftLbId });
      pushToast({ title: 'Load balancer updated', description: 'Fixed ports and DNS records updated.', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not change load balancer', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingLb = false;
    }
  }

  async function addPort(): Promise<void> {
    savingPort = true;
    try {
      const ext = portExposure === 'internal' || !portExternal ? undefined : Number(portExternal);
      const p = await api.post<ServerPort>(`/servers/${serverId}/ports`, {
        name: portName.trim() || 'port',
        port: Number(portNum),
        protocol: portProto,
        exposure: portExposure,
        ...(ext ? { externalPort: ext } : {})
      });
      if (server) server = { ...server, ports: [...server.ports, p] };
      portOpen = false;
      portExternal = undefined;
      pushToast({ title: `Port ${p.allocatedPort ?? p.port}/${p.protocol} added`, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not add the port', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingPort = false;
    }
  }

  async function removePort(): Promise<void> {
    const p = deletePort;
    if (!p) return;
    try {
      await api.delete(`/servers/${serverId}/ports/${p.id}`);
      if (server) server = { ...server, ports: server.ports.filter((x) => x.id !== p.id) };
      pushToast({ title: `Port ${p.name} removed`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Could not remove the port', description: errorMessage(err), tone: 'danger' });
    } finally {
      deletePort = null;
    }
  }

  // --- Config files from the template ----------------------------------------------------
  let applyingConfig = $state(false);
  async function applyConfig(): Promise<void> {
    applyingConfig = true;
    try {
      const res = await api.post<{ updated: string[] }>(`/servers/${serverId}/config/apply`, {});
      const n = res.updated?.length ?? 0;
      pushToast({ title: n ? `Updated ${n} config file${n === 1 ? '' : 's'}` : 'Config files already match', description: res.updated?.join(', '), tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not write the config files', description: errorMessage(err), tone: 'danger' });
    } finally {
      applyingConfig = false;
    }
  }

  // --- Activity --------------------------------------------------------------------------
  let audit = $state<AuditLogRecord[]>([]);
  let auditLoading = $state(false);
  async function loadAudit(): Promise<void> {
    auditLoading = true;
    try {
      audit = await api.get<AuditLogRecord[]>(`/servers/${serverId}/audit-logs?limit=50`);
    } catch {
      audit = [];
    } finally {
      auditLoading = false;
    }
  }
  const auditColumns: TableColumn<AuditLogRecord>[] = [
    { key: 'createdAt', label: 'When', text: (a) => when(a.createdAt) },
    { key: 'actorUsername', label: 'Who', text: (a) => who(a) },
    { key: 'action', label: 'What', text: (a) => actionWord(a.action) }
  ];

  const actionWord = (a: string) => a.replace(/^server\./, '').replaceAll('.', ' ').replaceAll('_', ' ');
  const who = (a: AuditLogRecord) => a.actorUsername || a.actorUserId || 'Halcyon';
  let auditFilters = $state<ActiveFilter[]>([]);
  let auditQuery = $state('');
  const auditFields = $derived([
    { key: 'action', label: 'What', options: [...new Set(audit.map((a) => a.action))].sort().map((a) => ({ value: a, label: actionWord(a) })) },
    { key: 'who', label: 'Who', options: [...new Set(audit.map(who))].sort().map((w) => ({ value: w, label: w })) }
  ]);
  const auditRows = $derived(applyFilters(audit, auditFilters, (a, f) => (f === 'who' ? who(a) : f === 'action' ? a.action : f === 'word' ? actionWord(a.action) : JSON.stringify(a.metadata)), auditQuery, ['who', 'word', 'metadata']));

  function when(iso?: string | null): string {
    if (!iso) return 'Never';
    const d = new Date(iso);
    return Number.isNaN(d.getTime()) ? iso : d.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
  }

  // Load each tab's data when it is opened; counts for the upkeep tabs come along at once.
  $effect(() => {
    void serverId;
    if (canBackups) void loadBackups();
    if (canSchedules) void loadSchedules();
    if (running) void loadMods();
  });
  $effect(() => {
    if (tab === 'backups' && canBackups) void loadBackups();
    if (tab === 'mods' && running) void loadMods();
    if (tab === 'activity') void loadAudit();
  });

  const tabs = $derived<TabItem[]>([
    { value: 'console', label: 'Console' },
    { value: 'files', label: 'Files' },
    { value: 'backups', label: 'Backups', count: backups.length || undefined },
    { value: 'schedules', label: 'Schedules', count: schedules.length || undefined },
    { value: 'mods', label: 'Mods', count: mods.length || undefined },
    { value: 'startup', label: 'Startup' },
    { value: 'network', label: 'Network', count: server?.ports.length },
    { value: 'users', label: 'Users', count: grants.length || undefined },
    { value: 'activity', label: 'Activity' },
    { value: 'settings', label: 'Settings' }
  ]);

  // --- Settings --------------------------------------------------------------------------
  let rename = $state('');
  let resCpu = $state('');
  let resMem = $state('');
  let savingSettings = $state(false);
  let settingsInitFor = $state<string | null>(null);

  const serverCpuText = (s: Server) =>
    String(Math.round(parseCpuMillicores(s.resourceLimits.cpuLimit) / 100) / 10);
  const serverMemText = (s: Server) =>
    String(Math.round((parseMemoryBytes(s.resourceLimits.memoryLimit) / 1024 ** 3) * 10) / 10);

  $effect(() => {
    if (server && settingsInitFor !== server.id) {
      settingsInitFor = server.id;
      rename = server.name;
      resCpu = serverCpuText(server);
      resMem = serverMemText(server);
    }
  });

  const nameChanged = $derived(Boolean(server && rename.trim() && rename.trim() !== server.name));
  const resChanged = $derived(
    Boolean(server && (resCpu !== serverCpuText(server) || resMem !== serverMemText(server)))
  );
  const settingsDirty = $derived(nameChanged || resChanged);

  function discardServerSettings(): void {
    if (!server) return;
    rename = server.name;
    resCpu = serverCpuText(server);
    resMem = serverMemText(server);
  }

  async function toggleQuotaExempt(next: boolean): Promise<void> {
    if (!server) return;
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, { quotaExempt: next });
      pushToast({
        title: next ? 'Server excluded from quotas' : 'Server included in quotas',
        tone: 'success'
      });
    } catch (err) {
      pushToast({ title: 'Could not update quota policy', description: errorMessage(err), tone: 'danger' });
    }
  }

  async function saveServerSettings(): Promise<void> {
    if (!server || !settingsDirty) return;
    const payload: Record<string, unknown> = {};
    if (nameChanged) payload.name = rename.trim();
    if (resChanged) {
      const cpuM = Math.round(Number(resCpu) * 1000);
      const memMi = Math.round(Number(resMem) * 1024);
      if (!(cpuM >= 100) || !(memMi >= 256)) {
        pushToast({ title: 'At least 0.1 cores and 0.25 GiB', tone: 'warning' });
        return;
      }
      const rl = server.resourceLimits;
      const ratio = (req: number, lim: number) => (lim > 0 ? Math.min(1, req / lim) : 1);
      const cpuReq = Math.max(50, Math.round(cpuM * ratio(parseCpuMillicores(rl.cpuRequest), parseCpuMillicores(rl.cpuLimit))));
      const memReq = Math.max(128, Math.round(memMi * ratio(parseMemoryBytes(rl.memoryRequest), parseMemoryBytes(rl.memoryLimit))));
      payload.resourceLimits = {
        cpuRequest: `${cpuReq}m`,
        cpuLimit: `${cpuM}m`,
        memoryRequest: `${memReq}Mi`,
        memoryLimit: `${memMi}Mi`
      };
    }
    savingSettings = true;
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, payload);
      rename = server.name;
      resCpu = serverCpuText(server);
      resMem = serverMemText(server);
      pushToast({
        title: 'Server settings saved',
        description: resChanged && server.status !== 'stopped' ? 'The server restarts with the new size.' : undefined,
        tone: 'success'
      });
    } catch (err) {
      pushToast({ title: 'Could not save settings', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingSettings = false;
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

  // --- Why it does not start -------------------------------------------------------------
  const sched = $derived(server && server.status !== 'running' && server.status !== 'stopped' ? parseScheduling(server.statusMessage) : null);
  const need = $derived(
    server
      ? { cpu: parseCpuMillicores(server.resourceLimits.cpuRequest || server.resourceLimits.cpuLimit), mem: parseMemoryBytes(server.resourceLimits.memoryRequest || server.resourceLimits.memoryLimit) }
      : { cpu: 0, mem: 0 }
  );
  /** The node with the most free CPU, ignoring this server's own (pending) pod. */
  const roomiest = $derived.by(() => {
    let best: { name: string; cpu: number; mem: number } | null = null;
    for (const n of nodes) {
      if (!n.ready || n.cpuAllocatableMilli == null) continue;
      const own = (n.workloads ?? []).filter((w) => w.serverId === server?.id);
      const cpu = Math.max(0, (n.cpuAllocatableMilli ?? 0) - (n.cpuRequestedMilli ?? 0) + own.reduce((a, w) => a + w.cpuRequestMilli, 0));
      const mem = Math.max(0, (n.memoryAllocatableBytes ?? 0) - (n.memoryRequestedBytes ?? 0) + own.reduce((a, w) => a + w.memoryRequestBytes, 0));
      if (!best || cpu > best.cpu) best = { name: n.name, cpu, mem };
    }
    return best;
  });
  let showRaw = $state(false);

  const nodeOptions = $derived([{ value: '', label: 'Any node (scheduler decides)' }, ...nodes.map((n) => ({ value: n.name, label: `${n.name}${n.ready ? '' : ' (not ready)'}` }))]);
</script>

{#snippet endpointCell(p: ServerPort)}
  {@const extPort = p.allocatedPort ?? p.externalPort ?? p.port}
  {#if p.exposure === 'internal'}
    <span class="u-muted">Cluster only</span>
  {:else if server?.dns?.hostname}
    <CopyValue value={`${server.dns.hostname}:${extPort}`} />
  {:else}
    <span class="u-mono">{extPort}</span>
  {/if}
{/snippet}

{#snippet backupState(b: BackupRecord)}
  <Status tone={b.status === 'ready' || b.status === 'completed' ? 'success' : b.status === 'failed' ? 'danger' : 'info'} busy={b.status === 'creating' || b.status === 'pending' || b.status === 'running'}>{b.status}</Status>
{/snippet}

<PageLayout variant={tab === 'settings' ? 'settings' : 'default'} class={tab === 'console' ? 'sd-page sd-console-page' : 'sd-page'}>
  {#snippet header()}
    <header class="sd-head">
      <div class="sd-crumbs"><Breadcrumbs items={[{ label: 'Servers', href: '/' }, { label: server?.name ?? serverId }]} /></div>
      {#if server}
        <ServerBanner {server} {address} startedAt={stats?.startedAt}>
          {#snippet actions()}
            {#if canPower}
              {#if running || stopping}
                <Button icon="stop" disabled={stopping} onclick={() => void power('stop')}>Stop</Button>
              {:else}
                <Button variant="primary" icon="play" onclick={() => void power('start')}>Start</Button>
              {/if}
              <Button icon="refresh" disabled={!running || stopping} aria-keyshortcuts="R" title="Restart (R)" onclick={() => void power('restart')}>Restart</Button>
              <Button variant="danger" disabled={!running} onclick={() => (confirm = 'kill')}>Kill</Button>
            {/if}
          {/snippet}
        </ServerBanner>
      {:else}
        <h1 class="sd-loading">Loading…</h1>
      {/if}
      <div class="sd-tabs"><Tabs items={tabs} value={tab} onchange={setTab} /></div>
    </header>
  {/snippet}
    {#if error}<Callout tone="danger" word="Error">{error}</Callout>{/if}
    {#if javaProblem}
      <Callout tone="danger" word="Wrong Java version">
        This version of the game needs Java {javaProblem.needs}; the server runs Java {javaProblem.has}.
        {#snippet action()}
          {#if javaProblem?.fix && canEditConfig}<Button size="sm" loading={fixingJava} onclick={() => void fixJava()}>{running && canPower ? `Switch to Java ${javaProblem.fix.java} and restart` : `Switch to Java ${javaProblem.fix.java}`}</Button>{/if}
        {/snippet}
      </Callout>
    {/if}
    {#if server?.clusterWarning}<Callout tone="warning" word="Cluster">{server.clusterWarning}</Callout>{/if}
    {#if sched && server}
      <section class="sd-wait" aria-labelledby="sd-wait-title">
        <div class="sd-wait-text">
          <h2 id="sd-wait-title"><Icon name="clock" size={16} />Waiting for room on a node</h2>
          {#if (sched.blockers.includes('cpu') || sched.blockers.includes('memory')) && roomiest}
            <p>
              {server.name} reserves {coresOf(need.cpu)} and {bytesOf(need.mem)}. The node with the most room, {roomiest.name}, has
              <span data-short={roomiest.cpu < need.cpu ? '' : undefined}>{coresOf(roomiest.cpu)}</span> and
              <span data-short={roomiest.mem < need.mem ? '' : undefined}>{bytesOf(roomiest.mem)}</span> free.
            </p>
          {:else}
            <p>{sched.blockers.map((b) => BLOCKER_TEXT[b]).join(' ')}</p>
          {/if}
          <p class="sd-wait-sub">
            It starts by itself once a node has room.
            <a href="/nodes">See what uses the nodes</a>
            <button type="button" class="sd-wait-raw-btn" aria-expanded={showRaw} onclick={() => (showRaw = !showRaw)}>{showRaw ? 'Hide' : 'Show'} the scheduler's message</button>
          </p>
          {#if showRaw}<p class="sd-wait-raw">{sched.raw}</p>{/if}
        </div>
        <div class="sd-wait-do">
          {#if sched.blockers.includes('cpu') || sched.blockers.includes('memory')}
            <Button size="sm" variant="primary" onclick={() => setTab('settings')} disabled={!canEditConfig}>Make it smaller</Button>
          {:else if sched.blockers.includes('affinity')}
            <Button size="sm" variant="primary" onclick={() => setTab('settings')}>Change node</Button>
          {/if}
          {#if canPower}<Button size="sm" onclick={() => void power('stop')}>Stop trying</Button>{/if}
        </div>
      </section>
    {:else if server?.statusMessage && server.status !== 'running' && server.status !== 'stopped'}
      <Callout
        tone={server.status === 'failed' ? 'danger' : server.status === 'degraded' ? 'warning' : 'info'}
        word={server.status === 'failed' ? 'Failed' : server.status === 'degraded' ? 'Problem' : 'Starting'}
      >
        {server.statusMessage}
      </Callout>
    {/if}

    {#if tab === 'console'}
      <div class="sd-console">
        <Terminal
          lines={consoleLines}
          {history}
          height="100%"
          toolbar
          fileName={server?.slug ?? 'console'}
          prompt="container@halcyon~"
          placeholder={running ? 'Type a command, ↑ for history' : 'Start the server to send commands'}
          disabled={!connected || !running || !canConsole}
          disabledText={!canConsoleRead ? 'Missing server.console.read permission' : !canConsole ? 'You can read but not send commands' : running ? 'Connecting…' : 'Server is offline'}
          onsubmit={send}
        />
        <aside class="sd-side" aria-label="Server overview">
          <section class="sd-sec sd-connect">
            <span class="sd-k">Connect</span>
            {#if address}
              <CopyValue value={address} />
            {:else}
              <span class="sd-of">{running ? 'Waiting for an address…' : 'Start the server to get an address'}</span>
            {/if}
            <dl class="sd-facts">
              <div><dt>Status</dt><dd>{sched ? 'Waiting for a node' : server?.status === 'failed' ? 'Down' : server?.status === 'degraded' ? 'Unhealthy' : running && stats?.startedAt ? `Up ${formatUptime(stats.startedAt)}` : server?.status === 'starting' ? 'Starting…' : running ? 'Running' : 'Offline'}</dd></div>
              <div><dt>Node</dt><dd>{server?.activeNode || server?.preferredNode || 'Any node'}</dd></div>
              {#if stats?.restartCount}<div><dt>Restarts</dt><dd>{stats.restartCount}× by Kubernetes</dd></div>{/if}
            </dl>
          </section>

          <section class="sd-sec">
            <Progress
              label="CPU"
              value={live?.cpuPct ?? 0}
              max={100}
              live
              meta={live?.cpuPct != null ? `${live.cpuPct} % of ${cpuCores} ${cpuCores === '1' ? 'core' : 'cores'}` : `${cpuCores} ${cpuCores === '1' ? 'core' : 'cores'}`}
            />
            {#if running && cpuHistory.length > 1}<Sparkline data={cpuHistory} min={0} width={222} height={28} label="CPU over the last two minutes" />{/if}
          </section>

          <section class="sd-sec">
            <Progress
              label="Memory"
              value={live?.memPct ?? 0}
              max={100}
              live
              meta={live?.memoryMi != null ? `${formatMi(live.memoryMi)} of ${memLimit}` : memLimit}
            />
            {#if running && memHistory.length > 1}<Sparkline data={memHistory} min={0} width={222} height={28} label="Memory over the last two minutes" />{/if}
          </section>

          <section class="sd-sec">
            <div class="sd-row">
              <span class="sd-k">Storage</span>
              <span class="sd-v">{server ? `${server.storageSizeGi} GiB` : ''} <span class="sd-of">on {server?.storageClass || 'the default class'}</span></span>
            </div>
          </section>

          {#if running && stats && !stats.available && stats.message}
            <p class="sd-sec sd-of">{stats.message}</p>
          {/if}
        </aside>
      </div>
    {:else if tab === 'files'}
      {#if !canReadFiles}
        <Callout tone="warning" word="Restricted">You do not have permission to view this server's files.</Callout>
      {:else if server && !running}
        <Callout tone="info" word="Offline">Start the server to browse and edit files inside the container.</Callout>
      {:else}
        {#if filesError}<Callout tone="danger" word="Files">{filesError}</Callout>{/if}
        <input bind:this={uploadInput} type="file" multiple hidden onchange={(ev) => { const el = ev.currentTarget as HTMLInputElement; void upload(el.files ? [...el.files] : []); el.value = ''; }} />
        <FileBrowser
          {path}
          entries={kitEntries}
          loading={filesLoading}
          rootLabel="container"
          bind:selected={selectedFiles}
          onnavigate={(p) => void loadFiles(p)}
          onopen={(_, p) => void openFile(p)}
          onupload={canWriteFiles && running ? (files) => void upload(files) : undefined}
          menu={fileMenu}
        >
          {#snippet toolbar()}
            <RefreshButton size="sm" onrefresh={async () => { await loadFiles(); return !filesError; }}>Refresh</RefreshButton>
            {#if canWriteFiles}
              <Button size="sm" icon="plus" disabled={!running} onclick={() => (newEntry = 'file')}>New file</Button>
              <Button size="sm" icon="folder-open" disabled={!running} onclick={() => (newEntry = 'dir')}>New folder</Button>
              <Button size="sm" icon="upload" disabled={!running} onclick={() => uploadInput?.click()}>Upload</Button>
            {/if}
          {/snippet}
          {#snippet bulk(names)}
            {#if canWriteFiles}
              <Button size="sm" icon="archive" disabled={!running} onclick={() => ((compressName = `${names.length === 1 ? names[0] : 'files'}.tar.gz`), (compressOpen = true))}>Compress</Button>
              <Button size="sm" variant="danger" disabled={!running} aria-keyshortcuts="X" onclick={() => (deleteTargets = names.map((n) => (path.endsWith('/') ? path : path + '/') + n))}>Delete {names.length}</Button>
            {/if}
          {/snippet}
        </FileBrowser>
        {#if canWriteFiles}<p class="u-muted sd-hint">Drop files onto the list to upload them here.</p>{/if}
      {/if}
    {:else if tab === 'backups'}
      <div class="sd-users-head">
        <p class="u-muted">A backup is a copy of the whole volume. Make one before an update or a big change to the world.</p>
        {#if canBackups}<Button size="sm" variant="primary" icon="plus" onclick={() => ((backupName = ''), (backupOpen = true))}>Make a backup</Button>{/if}
      </div>
      <Table columns={backupColumns} rows={backups} loading={backupsLoading} rowKey={(b) => b.id}>
        {#snippet rowActions(b)}
          {#if canBackups}<Button size="sm" variant="ghost" onclick={() => (deleteBackup = b)}>Delete</Button>{/if}
        {/snippet}
        {#snippet empty()}
          <EmptyState title="No backups yet" description="Make one now, or let a schedule make one every night." />
        {/snippet}
      </Table>
    {:else if tab === 'schedules'}
      <div class="sd-users-head">
        <p class="u-muted">Let Halcyon restart, back up or run a command on its own, for example every night at 4.</p>
        {#if canSchedules}<Button size="sm" variant="primary" icon="plus" onclick={() => editSchedule(null)}>New schedule</Button>{/if}
      </div>
      {#if schedules.length}
        <ul class="sd-sched">
          {#each schedules as sc (sc.id)}
            <li>
              <button type="button" class="sd-sched-main" disabled={!canSchedules} onclick={() => editSchedule(sc)}>
                <strong>{sc.name}</strong>
                <span class="u-muted">{ACTIONS.find((a) => a.value === sc.action)?.label}{sc.action === 'command' && typeof sc.payload.command === 'string' ? `: ${sc.payload.command}` : ''} · {describeCron(sc.cronExpr)}</span>
                <span class="u-muted sd-sched-last">{sc.lastRunAt ? `Last ran ${when(sc.lastRunAt)}` : 'Has not run yet'}</span>
              </button>
              <Switch checked={sc.enabled} disabled={!canSchedules} label={sc.enabled ? 'On' : 'Paused'} onchange={(on) => void toggleSchedule(sc, on)} />
            </li>
          {/each}
        </ul>
      {:else}
        <EmptyState title="Nothing planned" description="A nightly backup is a good first schedule." />
      {/if}
    {:else if tab === 'mods'}
      {#if server && !running}
        <Callout tone="info" word="Offline">Start the server to list, upload, or remove mods and plugins.</Callout>
      {:else}
        <input bind:this={modInput} type="file" accept=".jar,.zip" multiple hidden onchange={(ev) => { const el = ev.currentTarget as HTMLInputElement; if (el.files?.length) void uploadMods([...el.files]); el.value = ''; }} />
        <div class="sd-users-head">
          <p class="u-muted">Mods and plugins in <span class="u-mono">/mods</span> and <span class="u-mono">/plugins</span>. New ones load on the next restart.</p>
          <div class="sd-row">
            <RefreshButton size="sm" variant="ghost" onrefresh={loadMods}>Refresh</RefreshButton>
            {#if canMods}<Button size="sm" variant="primary" icon="upload" disabled={!running} onclick={() => modInput?.click()}>Add mod or plugin</Button>{/if}
          </div>
        </div>
        <Table columns={modColumns} rows={mods} loading={modsLoading} rowKey={(m) => m.path}>
          {#snippet rowActions(m)}
            {#if canMods}<Button size="sm" variant="ghost" disabled={!running} onclick={() => (deleteMod = m)}>Remove</Button>{/if}
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No mods or plugins" description="Add .jar or .zip files here, or drop them into the folder under Files." />
          {/snippet}
        </Table>
      {/if}
    {:else if tab === 'startup' && server}
      <div class="sd-startup">
        <Card title="Startup command" description="Variables are filled in when the container starts.">
          <pre class="sd-cmd u-mono">{startupCommand || 'The template has no startup command.'}</pre>
        </Card>
        {#if imageOptions.length > 1}
          <Card title="Runtime" description="The version the game runs on; a change applies on the next start.">
            <div class="sd-grid-2"><Select bind:value={image} label={imageOptions.every((o) => javaOf(o.value)) ? 'Java version' : 'Image'} options={imageOptions} hint={image} disabled={!canEditConfig} /></div>
          </Card>
        {/if}
        <Card title="Variables" description="Set by the template; changes apply on the next start.">
          {#snippet aside()}
            {#if canEditConfig}<Button size="sm" disabled={!running} loading={applyingConfig} onclick={() => void applyConfig()}>Write config files</Button>{/if}
          {/snippet}
          <KeyValueEditor bind:rows={variables} keyLabel="Variable" valueLabel="Value" editableKeys={isAdmin()} disabled={!canEditConfig} />
          {#if lockedVariables.length}
            <div class="sd-locked">
              <KeyValue items={lockedVariables} />
            </div>
          {/if}
        </Card>
        <Card title="Placement" description="Which node the server runs on.">
          <div class="sd-grid-2">
            <Select bind:value={preferredNode} label="Node" options={nodeOptions} disabled={!canEditConfig || !canSelectNode} />
            <Select
              value={schedulingMode}
              label="Rule"
              disabled={!canEditConfig || !canSelectNode}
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
      </div>
    {:else if tab === 'network' && server}
      {#if dnsInfo}<ServerAddress {server} info={dnsInfo} canEdit={canEditConfig} onsaved={(s) => (server = s)} />{/if}
      {#if loadBalancers.length > 0}
        <Card title="Load balancer route" description={serverLb ? `Fixed port pool ${serverLb.portRangeStart} to ${serverLb.portRangeEnd}${serverLb.publicTarget ? ` · Public target ${serverLb.publicTarget}` : ''}` : 'Select which LoadBalancer endpoint routes traffic to this server.'}>
          {#if loadBalancers.length > 1}
            <Select
              label="Assigned load balancer"
              bind:value={draftLbId}
              disabled={!canEditConfig || savingLb}
              options={loadBalancers.map((lb) => ({
                value: lb.id,
                label: `${lb.name}${lb.publicTarget ? ` (${lb.publicTarget})` : ''} · ${lb.portRangeStart} to ${lb.portRangeEnd}`
              }))}
            />
          {:else if serverLb}
            <p class="u-muted u-type-small">{serverLb.name}{serverLb.publicTarget ? ` (${serverLb.publicTarget})` : ''} · Fixed port pool {serverLb.portRangeStart} to {serverLb.portRangeEnd}</p>
          {/if}
        </Card>
      {/if}
      <div class="sd-users-head">
        <p class="u-muted">Permanent port allocations routed via the server's load balancer (never dynamic across restarts).</p>
        {#if canEditConfig}<Button size="sm" variant="primary" icon="plus" onclick={() => (portOpen = true)}>Add port</Button>{/if}
      </div>
      <Table columns={portColumns} rows={server.ports} rowKey={(p) => p.id}>
        {#snippet rowActions(p)}
          {#if canEditConfig}<Button size="sm" variant="ghost" onclick={() => (deletePort = p)}>Remove</Button>{/if}
        {/snippet}
        {#snippet empty()}This server exposes no ports.{/snippet}
      </Table>
    {:else if tab === 'users'}
      <ResourceAccess
        title="Server access"
        description={`${server?.ownerName ? `The owner (${server.ownerName})` : 'The owner'} has full control. Assign Viewer (read-only), Admin (operator), Co-Owner (superuser), or Custom permissions to others.`}
        addLabel="Add user or group"
        drawerTitle="Server access"
        drawerDescription="Give a friend or group read-only, admin, co-owner, or custom access."
        grants={grantRows}
        principals={sharePrincipals}
        rolePresets={shareRolePresets}
        permissions={availableSharePerms}
        canManage={canShare}
        emptyTitle="Only the owner has access"
        emptyDescription="Add a friend or an Authentik group with Viewer, Admin, or Co-Owner access."
        onsave={saveResourceGrant}
        onremove={removeResourceGrant}
      />
    {:else if tab === 'activity'}
      <div class="sd-users-head">
        <p class="u-muted">Who started, changed or backed up this server, newest first.</p>
        <RefreshButton size="sm" variant="ghost" onrefresh={loadAudit}>Refresh</RefreshButton>
      </div>
      <FilterBar fields={auditFields} bind:filters={auditFilters} bind:search={auditQuery} searchPlaceholder="Search who or what" summary={auditRows.length === audit.length ? `${audit.length} ${audit.length === 1 ? 'entry' : 'entries'}` : `${auditRows.length} of ${audit.length}`} />
      <Table columns={auditColumns} rows={auditRows} loading={auditLoading} rowKey={(a) => a.id}>
        {#snippet empty()}
          <EmptyState title={audit.length ? 'No entry matches' : 'Nothing recorded yet'} description={audit.length ? 'Change the search or remove a filter.' : 'Power actions, edits and backups show up here.'} />
        {/snippet}
      </Table>
    {:else if tab === 'settings' && server}
      <div class="sd-startup">
        <Card title="Server name">
          <Input bind:value={rename} label="Name" disabled={!canEditConfig} />
        </Card>
        <Card title="Server banner" description="Shown on Home for everyone who can view this server. A personal banner takes priority on that device.">
          {#if server.bannerRevision}
            <img class="sd-banner" src={'/api/v1/servers/' + server.id + '/banner?v=' + server.bannerRevision} alt="Current server banner" />
          {/if}
          {#if canEditConfig}
            <input hidden type="file" bind:this={bannerPicker} accept="image/jpeg,image/png,image/webp" onchange={(e) => {
              const file = e.currentTarget.files?.[0];
              e.currentTarget.value = '';
              if (file) void saveBanner(file);
            }} />
            <div class="sd-inline">
              <Button loading={savingBanner} onclick={() => bannerPicker?.click()}>Upload banner</Button>
              <Button variant="ghost" disabled={savingBanner || !server.bannerRevision} onclick={() => void saveBanner(null)}>Restore default</Button>
              <span class="u-muted">PNG, JPEG or WebP up to 12 MB</span>
            </div>
          {:else if !server.bannerRevision}
            <span class="u-muted">Default game artwork</span>
          {/if}
        </Card>
        <Card title="Resources" description="What the server may use. Kubernetes reserves part of it on a node; a bigger server needs a node with that much free.">
          {#if server.quotaExempt}
            <Callout tone="info" word="Event server (quota-exempt)">
              This server does not count against the owner's contingent.{isAdmin() ? '' : ' Resource specs are locked by an administrator.'}
            </Callout>
          {/if}
          <div class="sd-grid-2">
            <Input bind:value={resCpu} label="CPU (cores)" type="number" step="0.5" min="0.1" mono disabled={!canEditConfig || (server.quotaExempt && !isAdmin())} />
            <Input bind:value={resMem} label="Memory (GiB)" type="number" step="0.5" min="0.25" mono disabled={!canEditConfig || (server.quotaExempt && !isAdmin())} />
          </div>
          <p class="sd-res-note">
            Reserves {coresOf(need.cpu)} and {bytesOf(need.mem)} on its node{#if roomiest}; the roomiest node has {coresOf(roomiest.cpu)} and {bytesOf(roomiest.mem)} free{/if}.
          </p>
        </Card>
        {#if isAdmin()}
          <Section title="Quota policy">
            <SettingRow
              title="Exclude from owner's contingent (event mode)"
              description="Locks CPU and memory edits for non-admins and does not count toward quotas."
            >
              <Switch
                label="Quota exempt"
                hideLabel
                checked={Boolean(server.quotaExempt)}
                onchange={(v) => void toggleQuotaExempt(v)}
              />
            </SettingRow>
          </Section>
        {/if}
        <Card title="Details">
          <KeyValue
            items={[
              { label: 'Server ID', value: server.id, mono: true, copy: true },
              { label: 'Image', value: server.image || 'Template default', mono: true },
              { label: 'Runtime', value: server.runtime, mono: true },
              { label: 'Namespace', value: server.k8sNamespace, mono: true },
              { label: 'Volume', value: `${server.storageSizeGi} GiB on ${server.storageClass}` },
              { label: 'Limits', value: `${formatCores(server.resourceLimits.cpuLimit)}, ${formatMemory(server.resourceLimits.memoryLimit)} memory` },
              { label: 'Created', value: new Date(server.createdAt).toLocaleString() }
            ]}
          />
        </Card>
        <Card title="Reinstall" description="Runs the template's setup again. Files it creates are replaced; the volume and your worlds stay.">
          <div><Button disabled={!(canEditConfig || canPower)} onclick={() => (confirm = 'reinstall')}>Reinstall {server.name}</Button></div>
        </Card>
        <Card title="Delete server" description="Removes the pod, its volume with all files, and the ports. This cannot be undone.">
          <div><Button variant="danger" disabled={!canDelete} aria-keyshortcuts="X" title="Delete (X)" onclick={() => (confirm = 'delete')}>Delete {server.name}</Button></div>
        </Card>
      </div>
    {/if}

  {#snippet footer()}
    {#if tab === 'startup' && server}
      <StickySaveBar
        dirty={canEditConfig && startupDirty}
        saving={savingStartup}
        summary="Unsaved startup or placement changes"
        onsave={() => void saveStartup()}
        ondiscard={() => server && resetStartup(server)}
      />
    {:else if tab === 'network' && server}
      <StickySaveBar
        dirty={canEditConfig && lbDirty}
        saving={savingLb}
        summary="Unsaved load balancer route change"
        onsave={() => void saveLoadBalancer()}
        ondiscard={() => (draftLbId = server?.loadBalancerId ?? serverLb?.id ?? '')}
      />
    {:else if tab === 'settings' && server}
      <StickySaveBar
        dirty={canEditConfig && settingsDirty}
        saving={savingSettings}
        summary="Unsaved server settings"
        onsave={() => void saveServerSettings()}
        ondiscard={discardServerSettings}
      />
    {/if}
  {/snippet}
</PageLayout>

<Drawer
  open={Boolean(editing)}
  title={editing?.path ?? ''}
  description={editing && editing.content !== editing.original ? 'Unsaved changes · Ctrl+S saves' : 'Ctrl+S saves'}
  size="xl"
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

<Drawer open={newEntry !== null} title={newEntry === 'dir' ? 'New folder' : 'New file'} description={`In ${path}`} size="sm" onclose={() => (newEntry = null)}>
  <form id="new-entry" onsubmit={createEntry}><Input bind:value={newFileName} label="Name" placeholder={newEntry === 'dir' ? 'plugins' : 'config.yml'} mono /></form>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (newEntry = null)}>Cancel</Button>
    <Button variant="primary" type="submit" form="new-entry" disabled={!newFileName.trim()}>Create</Button>
  {/snippet}
</Drawer>

<Drawer open={renameFrom !== null} title="Rename" description={renameFrom ?? ''} size="sm" onclose={() => (renameFrom = null)}>
  <form id="rename-entry" onsubmit={submitRename}><Input bind:value={renameTo} label="New name" mono /></form>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (renameFrom = null)}>Cancel</Button>
    <Button variant="primary" type="submit" form="rename-entry" disabled={!renameTo.trim()}>Rename</Button>
  {/snippet}
</Drawer>

<Drawer open={compressOpen} title="Create archive" description={`${selectedFiles.length} selected in ${path}`} size="sm" onclose={() => (compressOpen = false)}>
  <form id="compress" onsubmit={compress} class="sd-compress">
    <Input bind:value={compressName} label="Archive name" mono />
    <p class="u-muted sd-hint">Creates a .tar.gz archive (or .zip if supported by the container).</p>
  </form>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (compressOpen = false)}>Cancel</Button>
    <Button variant="primary" type="submit" form="compress" disabled={!compressName.trim()}>Create</Button>
  {/snippet}
</Drawer>

<Drawer open={backupOpen} title="Make a backup" description="Copies the whole volume. The server keeps running." size="sm" onclose={() => (backupOpen = false)}>
  <form id="backup" onsubmit={createBackup}><Input bind:value={backupName} label="Name (optional)" placeholder="before-update" /></form>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (backupOpen = false)}>Cancel</Button>
    <Button variant="primary" type="submit" form="backup" loading={creatingBackup}>Make backup</Button>
  {/snippet}
</Drawer>

<Drawer open={scheduleDrawer} title={scheduleId ? 'Edit schedule' : 'New schedule'} description="What Halcyon does, and when." size="md" onclose={() => (scheduleDrawer = false)}>
  <div class="sd-grant">
    <Input bind:value={schedName} label="Name" placeholder="Nightly backup" />
    <Select value={schedAction} label="What" options={ACTIONS} onchange={(v) => (schedAction = v as ScheduleRecord['action'])} />
    {#if schedAction === 'command'}<Input bind:value={schedCommand} label="Command" placeholder="say Restarting in 5 minutes" mono />{/if}
    <CronInput bind:value={schedCron} label="When" />
    <Switch bind:checked={schedEnabled} label="On" description="Paused schedules stay saved but do not run." />
  </div>
  {#snippet footer()}
    {#if scheduleId}<Button variant="ghost" onclick={() => ((deleteSchedule = schedules.find((x) => x.id === scheduleId) ?? null), (scheduleDrawer = false))}>Delete</Button>{/if}
    <span class="u-spacer"></span>
    <Button variant="ghost" onclick={() => (scheduleDrawer = false)}>Cancel</Button>
    <Button variant="primary" disabled={!schedName.trim()} loading={savingSchedule} onclick={() => void saveSchedule()}>Save</Button>
  {/snippet}
</Drawer>

<Drawer open={portOpen} title="Add port" description="Another way in, for example RCON or a voice chat plugin." size="md" onclose={() => (portOpen = false)}>
  <div class="sd-grant">
    <div class="sd-grid-2">
      <Input bind:value={portName} label="Name" mono />
      <NumberInput bind:value={portNum} label="Container port" min={1} max={65535} />
    </div>
    <div class="sd-grid-2">
      <Select value={portProto} label="Protocol" options={[{ value: 'TCP', label: 'TCP' }, { value: 'UDP', label: 'UDP' }]} onchange={(v) => (portProto = v === 'UDP' ? 'UDP' : 'TCP')} />
      {#if isAdmin()}
        <Select value={portExposure} label="Reachable via" options={[{ value: 'loadbalancer', label: 'Load balancer' }, { value: 'nodeport', label: 'Node port' }, { value: 'hostport', label: 'Host port' }, { value: 'internal', label: 'Inside the cluster only' }]} onchange={(v) => (portExposure = v as typeof portExposure)} />
      {:else}
        <Select value={portExposure} label="Reachable via" options={[{ value: 'loadbalancer', label: 'Public domain / LB' }, { value: 'internal', label: 'Inside the cluster only' }]} onchange={(v) => (portExposure = v === 'internal' ? 'internal' : 'loadbalancer')} />
      {/if}
    </div>
    {#if portExposure !== 'internal'}
      <NumberInput
        bind:value={portExternal}
        label="External port (optional)"
        min={serverLb?.portRangeStart ?? dnsInfo?.portRangeStart ?? 1024}
        max={serverLb?.portRangeEnd ?? dnsInfo?.portRangeEnd ?? 65535}
        hint={`Leave empty to auto-allocate from ${serverLb?.portRangeStart ?? dnsInfo?.portRangeStart ?? 25500} to ${serverLb?.portRangeEnd ?? dnsInfo?.portRangeEnd ?? 25999}`}
      />
    {/if}
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (portOpen = false)}>Cancel</Button>
    <Button variant="primary" loading={savingPort} onclick={() => void addPort()}>Add port</Button>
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
  open={deleteTargets.length > 0}
  title={deleteTargets.length === 1 ? `Delete ${deleteTargets[0]}?` : `Delete ${deleteTargets.length} items?`}
  description="Removed from the server volume. A backup brings them back."
  confirmLabel="Delete"
  tone="danger"
  onclose={() => (deleteTargets = [])}
  onconfirm={deleteFiles}
/>
<ConfirmDialog
  open={confirm === 'reinstall'}
  title={`Reinstall ${server?.name ?? 'server'}?`}
  description="The template's setup runs again and replaces the files it creates. Worlds and the volume stay."
  confirmLabel="Reinstall"
  onclose={() => (confirm = null)}
  onconfirm={reinstall}
/>
<ConfirmDialog
  open={Boolean(deleteBackup)}
  title={`Delete backup ${deleteBackup?.name ?? ''}?`}
  description="This copy is gone for good. The server itself is not touched."
  confirmLabel="Delete backup"
  tone="danger"
  onclose={() => (deleteBackup = null)}
  onconfirm={removeBackup}
/>
<ConfirmDialog
  open={Boolean(deleteSchedule)}
  title={`Delete schedule ${deleteSchedule?.name ?? ''}?`}
  description="It will not run any more."
  confirmLabel="Delete"
  tone="danger"
  onclose={() => (deleteSchedule = null)}
  onconfirm={removeSchedule}
/>
<ConfirmDialog
  open={Boolean(deleteMod)}
  title={`Remove ${deleteMod?.name ?? ''}?`}
  description="The file is deleted. The server drops it on the next restart."
  confirmLabel="Remove"
  tone="danger"
  onclose={() => (deleteMod = null)}
  onconfirm={removeMod}
/>
<ConfirmDialog
  open={Boolean(deletePort)}
  title={`Remove port ${deletePort?.name ?? ''}?`}
  description="Nobody can connect through it any more."
  confirmLabel="Remove port"
  tone="danger"
  onclose={() => (deletePort = null)}
  onconfirm={removePort}
/>

<style>
  .sd-head { display: flex; flex-direction: column; }
  .sd-crumbs { padding: var(--space-6) var(--s-gutter) var(--space-3); }
  .sd-tabs { margin: var(--space-5) var(--s-gutter) var(--space-6); }
  .sd-loading { margin: 0 var(--s-gutter); font-size: 24px; line-height: 32px; font-weight: 600; }
  /* The ASCII field of the banner lies behind the whole page. */
  :global(.sd-page) { position: relative; isolation: isolate; }
  .sd-banner { display: block; width: 100%; height: clamp(140px, 20vw, 280px); object-fit: cover; border-radius: var(--radius-md); margin-bottom: var(--space-4); }
  :global(.sd-console-page > .u-main-body) { flex: 1; min-height: 0; }
  /* A message above the console keeps its full height; the console gives way. */
  :global(.sd-console-page > .u-main-body > .u-callout) { flex: none; }
  /* The console takes all the height left on the page, so there is no empty band under it. */
  .sd-console { flex: 1; min-height: 360px; display: grid; grid-template-columns: minmax(0, 1fr) 264px; grid-template-rows: minmax(0, 1fr); gap: var(--space-4); align-items: stretch; }
  .sd-console > :global(:first-child) { min-height: 0; height: 100%; }
  /* One surface, sections divided by hairlines: the overview reads as one thing, not four cards. */
  .sd-side { align-self: start; display: flex; flex-direction: column; min-width: 0; border-radius: var(--radius-md); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line); }
  .sd-sec { display: flex; flex-direction: column; gap: var(--space-2); margin: 0; padding: var(--space-4); min-width: 0; }
  .sd-sec + .sd-sec { border-top: 1px solid var(--line); }
  .sd-sec :global(svg) { max-width: 100%; }
  .sd-k { font-size: 13px; line-height: 18px; font-weight: 500; color: var(--ink); }
  .sd-v { font-size: 13px; line-height: 18px; font-variant-numeric: tabular-nums; color: var(--ink); text-align: right; }
  .sd-of { font-size: 13px; line-height: 18px; color: var(--ink-muted); }
  .sd-row { display: flex; align-items: baseline; justify-content: space-between; gap: var(--space-2); }
  .sd-connect :global(.u-copy-value) { font-family: var(--font-mono); font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sd-facts { display: grid; gap: var(--space-1); margin: 0; }
  .sd-facts div { display: flex; justify-content: space-between; gap: var(--space-3); font-size: 13px; line-height: 18px; }
  .sd-facts dt { color: var(--ink-muted); }
  .sd-facts dd { margin: 0; color: var(--ink); text-align: right; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sd-startup { display: flex; flex-direction: column; gap: var(--space-4); max-width: 960px; }
  .sd-locked { margin-top: var(--space-4); }
  .sd-cmd { margin: 0; padding: var(--space-3); border-radius: var(--radius-sm); background: var(--bg-200); white-space: pre-wrap; word-break: break-all; font-size: 13px; }
  .sd-grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-3); }
  .sd-users-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--space-3); }
  .sd-users-head p { margin: 0; }
  .sd-inline { display: flex; align-items: flex-end; gap: var(--space-3); max-width: 520px; }
  .sd-inline :global(> :first-child) { flex: 1; }
  .sd-hint { margin: 0; font-size: 12px; }
  .sd-sched { display: flex; flex-direction: column; margin: 0; padding: 0; list-style: none; border: 1px solid var(--line); border-radius: var(--radius-md); background: var(--bg-100); }
  .sd-sched li { display: flex; align-items: center; gap: var(--space-4); padding: var(--space-3) var(--space-4); }
  .sd-sched li + li { border-top: 1px solid var(--line); }
  .sd-sched-main { flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: flex-start; gap: 2px; padding: 0; border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; }
  .sd-sched-main:disabled { cursor: default; }
  .sd-sched-main span { font-size: 13px; }
  .sd-sched-last { font-size: 12px !important; }
  .sd-grant { display: flex; flex-direction: column; gap: var(--space-4); }
  .sd-compress { display: flex; flex-direction: column; gap: var(--space-3); }
  @media (max-width: 960px) {
    .sd-console { grid-template-columns: 1fr; }
    .sd-grid-2 { grid-template-columns: 1fr; }
  }
  /* Waiting to be scheduled: a calm panel, one sentence with the numbers, actions on the right. */
  .sd-wait { display: flex; align-items: flex-start; gap: var(--space-6); margin-bottom: var(--space-4); padding: var(--space-4) var(--space-5); border: 1px solid var(--line-strong); border-radius: var(--radius-lg); background: var(--bg-100); }
  .sd-wait-text { display: flex; flex-direction: column; gap: var(--space-2); flex: 1; min-width: 0; }
  .sd-wait-text h2 { display: flex; align-items: center; gap: var(--space-2); margin: 0; font-size: 15px; font-weight: 600; color: var(--ink); }
  .sd-wait-text h2 :global(.u-icon) { color: var(--warning); }
  .sd-wait-text p { margin: 0; font-size: 14px; line-height: 21px; color: var(--ink); max-width: 75ch; }
  .sd-wait-text [data-short] { color: var(--warning); font-weight: 600; }
  .sd-wait-text .sd-wait-sub { display: flex; flex-wrap: wrap; gap: var(--space-1) var(--space-4); font-size: 13px; color: var(--ink-muted); }
  .sd-wait-sub a, .sd-wait-raw-btn { padding: 0; border: 0; background: none; font: inherit; color: var(--ink-muted); text-decoration: underline; text-decoration-color: var(--line-strong); text-underline-offset: 3px; cursor: pointer; }
  .sd-wait-sub a:hover, .sd-wait-raw-btn:hover { color: var(--ink); }
  .sd-wait-raw { font-family: var(--font-mono); font-size: 12px !important; color: var(--ink-muted) !important; word-break: break-word; }
  .sd-wait-do { display: flex; gap: var(--space-2); flex: none; }
  @media (max-width: 800px) { .sd-wait { flex-direction: column; } }
  .sd-res-note { margin: var(--space-3) 0 0; font-size: 12px; color: var(--ink-subtle); }
</style>
