<script lang="ts">
  import { gamePort, isSecretKey } from '$lib/types/halcyon.js';
  import ServerIcon from '$lib/components/ServerIcon.svelte';
  import { untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { pollVisible } from '$lib/poll.js';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Badge,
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
    ErrorState,
    FileBrowser,
    FilterBar,
    applyFilters,
    type ActiveFilter,
    Input,
    KeyValue,
    KeyValueEditor,
    ListSkeleton,
    Card,
    PageGround,
    PageLayout,
    Progress,
    ResourceAccess,
    Section,
    Select,
    Skeleton,
    Sparkline,
    Status,
    StickySaveBar,
    SubNav,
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
    type SubNavItem,
    type TabItem,
    type TableColumn,
    Icon, Reveal, reveal
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { downloadServerFileUrl, openConsole, uploadServerFile } from '$lib/api/halcyon.js';
  import { getNodes, hasPerm, isAdmin } from '$lib/state/session.svelte.js';
  import GameSettings from '$lib/components/GameSettings.svelte';
  import PlayerLists from '$lib/components/PlayerLists.svelte';
  import AutoBackup from '$lib/components/AutoBackup.svelte';
  import { DEFAULT_KEEP, keepOf, keepOptions } from '$lib/autobackup.js';
  import ServerBanner from '$lib/components/ServerBanner.svelte';
  import ServerAddress from '$lib/components/ServerAddress.svelte';
  import { quotaOf, roomOf, tooBig } from '$lib/quota.js';
  import { BLOCKER_TEXT, parseScheduling, schedulingShort } from '$lib/scheduling.js';
  import { principalOptions } from '$lib/principals.js';
  import { STATUS_WORD, type DnsInfo } from '$lib/types/halcyon.js';
  import {
    bytesOf,
    coresOf,
    formatCores,
    formatMemory,
    formatMi,
    gameVersion,
    mapName,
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
    type MyQuotasResponse,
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

  const ROLE_LABELS: Record<ServerRole, string> = {
    viewer: 'Viewer',
    operator: 'Admin',
    co_owner: 'Co-owner',
    custom: 'Custom'
  };
  const ROLE_DESCRIPTIONS: Record<ServerRole, string> = {
    viewer: 'Sees the status, reads the console and browses files.',
    operator: 'Runs the server: power, commands, files, backups, schedules, mods and settings.',
    co_owner: 'Everything an admin can do, and may delete the server and share it.',
    custom: 'Pick each permission yourself.'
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
  let showInternal = $state(false);
  let iconPicker = $state<HTMLInputElement>();
  let bannerPicker = $state<HTMLInputElement>();
  let savingBanner = $state(false);

  async function savePicture(file: File | null, kind: 'banner' | 'icon' = 'banner') {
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
        const side = Math.min(bitmap.width, bitmap.height);
        const width = kind === 'icon' ? side : bitmap.width;
        const height = kind === 'icon' ? side : bitmap.height;
        const scale = kind === 'icon' ? Math.min(1, 384 / side) : Math.min(1, 1920 / width, 1080 / height);
        canvas.width = Math.max(1, Math.round(width * scale));
        canvas.height = Math.max(1, Math.round(height * scale));
        canvas.getContext('2d')!.drawImage(bitmap, (bitmap.width - width) / 2, (bitmap.height - height) / 2, width, height, 0, 0, canvas.width, canvas.height);
        bitmap.close();
        const limit = kind === 'icon' ? 349528 : 873812;
        for (const quality of [0.88, 0.75, 0.55, 0.36]) {
          const data = canvas.toDataURL('image/webp', quality);
          if (!data.startsWith('data:image/webp;base64,')) throw new Error('WebP export is unavailable in this browser.');
          image = data.split(',')[1]!;
          if (image.length <= limit) break;
        }
        if (image.length > limit) throw new Error('Please choose a smaller image.');
      }
      const revision = await api.put<string | null>('/servers/' + id + '/' + kind, { image });
      if (server?.id === id) server[kind === 'icon' ? 'iconRevision' : 'bannerRevision'] = revision;
      try { if (kind === 'banner') localStorage.removeItem('halcyon:banner:' + id); } catch { /* Storage disabled */ }
      pushToast({ title: file ? `Server ${kind} saved` : `Default ${kind} restored`, description: kind === 'icon' && hasPlayers ? 'Players see it in the game after the next start.' : undefined, tone: 'success' });
    } catch (err) {
      pushToast({ title: `Could not update ${kind}`, description: errorMessage(err), tone: 'danger' });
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
  const wantedTab = $derived(page.url.searchParams.get('tab') ?? 'console');
  // A link to a tab this person may not open leads to the console.
  const tab = $derived.by(() => {
    const known = tabs.some((t) => t.value === wantedTab) || sections.some((x) => x.id === wantedTab);
    // Whether this is Minecraft is known only once the template is here.
    return known || (!template && (wantedTab === 'players' || wantedTab === 'game')) ? wantedTab : 'console';
  });
  /** The settings are one tab with sections; every section keeps its own ?tab=. */
  const inSettings = $derived.by(() => sections.some((x) => x.id === tab) || tab === 'game');
  const wide = new MediaQuery('min-width: 961px');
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
    audit = [];
    loadErrors = {};
    arrived = {};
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

  const templateSlug = $derived(server?.templateSlug);
  $effect(() => {
    const slug = templateSlug;
    if (!slug) return;
    void api
      .get<TemplateRecord[]>('/templates')
      .then((list) => {
        if (server?.templateSlug !== slug) return;
        template = list.find((t) => t.slug === slug) ?? null;
        if (server) resetStartup(server);
      })
      .catch(() => {});
  });

  /** The power action on its way: its button spins and the others wait, so nothing is sent twice. */
  let acting = $state<Power | null>(null);
  const POWER_WORD: Record<Power, string> = { start: 'Starting', stop: 'Stopping', restart: 'Restarting', kill: 'Killing' };
  async function power(action: Power): Promise<void> {
    if (acting) return;
    acting = action;
    const id = serverId;
    try {
      const next = await api.post<Server>(`/servers/${id}/power`, { action });
      if (id !== serverId) return;
      server = next;
      pushToast({ title: `${POWER_WORD[action]} ${server.name}`, tone: 'info' });
      if ((action === 'start' || action === 'restart') && canConsoleRead && (!socket || socket.readyState !== WebSocket.OPEN)) {
        connect(false);
      }
    } catch (err) {
      pushToast({ title: `Could not ${action} ${server?.name ?? 'the server'}`, description: errorMessage(err), tone: 'danger' });
    } finally {
      acting = null;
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

  /** A dialog's own action is running: its button spins until the answer is there. */
  let working = $state(false);
  async function once(work: () => Promise<void>): Promise<void> {
    if (working) return;
    working = true;
    try {
      await work();
    } finally {
      working = false;
    }
  }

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

  let filesGen = 0;
  async function loadFiles(p = path): Promise<void> {
    // The last folder asked for wins, whichever answer comes first.
    const gen = ++filesGen;
    filesLoading = true;
    filesError = null;
    try {
      const rel = p.replace(/^\/+/, '');
      const res = await api.get<{ path: string; entries: FileEntry[] }>(`/servers/${serverId}/files?path=${encodeURIComponent(rel)}`);
      if (gen !== filesGen) return;
      path = '/' + res.path.replace(/^\/+/, '');
      entries = res.entries;
      selectedFiles = [];
    } catch (err) {
      if (gen === filesGen) filesError = errorMessage(err);
    } finally {
      if (gen === filesGen) filesLoading = false;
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

  const editDirty = $derived(Boolean(editing && editing.content !== editing.original));
  let savingFile = $state(false);
  let discardEdit = $state(false);
  async function saveFile(): Promise<void> {
    if (!editing || !editDirty || !canWriteFiles || savingFile) return;
    const { path: file, content } = editing;
    savingFile = true;
    try {
      await api.put(`/servers/${serverId}/files`, { path: file.replace(/^\/+/, ''), content });
      // Typing goes on while the file is saved: only what was sent counts as saved.
      if (editing?.path === file) editing.original = content;
      pushToast({ title: 'Saved', description: file, tone: 'success' });
      void loadFiles();
    } catch (err) {
      pushToast({ title: 'Save failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingFile = false;
    }
  }

  /** The editor steps aside for the question and comes back with the text when the answer is no. */
  function closeEditor(): void {
    if (editDirty && canWriteFiles) discardEdit = true;
    else editing = null;
  }

  async function deleteFiles(): Promise<void> {
    const targets = deleteTargets;
    try {
      for (const p of targets) await api.delete(`/servers/${serverId}/files?path=${encodeURIComponent(rel(p))}`);
      pushToast({ title: targets.length === 1 ? 'Deleted' : `Deleted ${targets.length} items`, description: targets.length === 1 ? targets[0] : undefined, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Delete failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      deleteTargets = [];
      // Also after a failure halfway: some of them may be gone already.
      await loadFiles();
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

  /** "Uploading 2 of 5" on the button while files are on their way. */
  let uploading = $state<string | null>(null);
  /** Sends the files one by one; true when all arrived. */
  async function sendFiles(list: File[], target: (f: File) => string): Promise<boolean> {
    if (uploading) return false;
    const id = serverId;
    let current = list[0]!.name;
    try {
      for (const [i, f] of list.entries()) {
        current = f.name;
        uploading = list.length === 1 ? 'Uploading' : `Uploading ${i + 1} of ${list.length}`;
        await uploadServerFile(id, target(f), f);
      }
      return true;
    } catch (err) {
      pushToast({ title: `${current} was not uploaded`, description: errorMessage(err), tone: 'danger' });
      return false;
    } finally {
      uploading = null;
    }
  }

  async function upload(list: File[]): Promise<void> {
    if (!canWriteFiles || !list.length) return;
    const folder = inFolder('');
    if (await sendFiles(list, (f) => rel(`${folder}/${f.name}`)))
      pushToast({ title: list.length === 1 ? `Uploaded ${list[0]!.name}` : `Uploaded ${list.length} files`, tone: 'success' });
    await loadFiles();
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
    if (/\.(properties|ini|cfg|conf|toml)$/.test(p)) return 'ini';
    if (/\.(sh|bash)$/.test(p)) return 'shell';
    return 'text';
  }

  // Only opening the tab goes to the top folder; the regular refresh of the server must not.
  const filesOpen = $derived(tab === 'files' && canReadFiles && running);
  $effect(() => {
    void serverId;
    if (filesOpen) void untrack(() => loadFiles('/'));
    else {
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
        secret: isSecretKey(d.key),
        description: `${d.label}. ${d.description}`
      })),
      ...(admin
        ? extraEntries.map(([key, value]) => ({
            key,
            value,
            secret: isSecretKey(key)
          }))
        : [])
    ];
    lockedVariables = [
      ...lockedDefs.map((d) => ({
        label: d.key,
        value: isSecretKey(d.key) ? '••••' : (s.envVars[d.key] ?? d.default),
        mono: true
      })),
      ...(!admin
        ? extraEntries.map(([key, value]) => ({
            label: key,
            value: isSecretKey(key) ? '••••' : value,
            mono: true
          }))
        : [])
    ];
    preferredNode = s.preferredNode ?? '';
    schedulingMode = s.schedulingMode;
    image = currentImage;
    savedVariables = variableText();
  }
  /** The variables as they were loaded, to tell whether somebody changed them. */
  let savedVariables = $state('');
  const variableText = () => JSON.stringify(variables.filter((v) => v.key).map((v) => [v.key, v.value]));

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
    return variableText() !== savedVariables;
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
    } catch (err) {
      yaml = `# Not available: ${errorMessage(err)}`;
    }
  }

  const startupOpen = $derived(tab === 'startup' && Boolean(server));
  $effect(() => {
    void serverId;
    if (startupOpen) void loadYaml();
  });

  // --- What could not be loaded, per tab -----------------------------------------------------
  let loadErrors = $state<Record<string, string | undefined>>({});
  /** Which lists have arrived once: only then "nothing here" is true. */
  let arrived = $state<Record<string, boolean>>({});
  async function fetchList<T>(key: string, path: string, take: (rows: T[]) => void): Promise<boolean> {
    const id = serverId;
    try {
      const rows = await api.get<T[]>(`/servers/${id}${path}`);
      if (id !== serverId) return false;
      take(rows);
      loadErrors[key] = undefined;
      arrived[key] = true;
      return true;
    } catch (err) {
      if (id === serverId) loadErrors[key] = errorMessage(err);
      return false;
    }
  }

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
      label: 'Co-owner',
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
              .map((p, i) => (i ? p.label[0]!.toLowerCase() + p.label.slice(1) : p.label))
              .join(', ') || 'Nothing allowed yet';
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
    await fetchList<Grant>('users', '/permissions', (rows) => (grants = rows));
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

  const EXPOSURE: Record<ServerPort['exposure'], string> = { loadbalancer: 'Load balancer', nodeport: 'Node port', hostport: 'Host port', internal: 'Inside the cluster' };
  const portColumns: TableColumn<ServerPort>[] = [
    { key: 'name', label: 'Port', render: portNameCell },
    { key: 'endpoint', label: 'Address', render: endpointCell },
    { key: 'port', label: 'Container port', mono: true, text: (p) => `${p.port}/${p.protocol}` },
    { key: 'exposure', label: 'Reachable via', text: (p) => EXPOSURE[p.exposure] ?? p.exposure }
  ];

  // --- Backups ---------------------------------------------------------------------------
  let backups = $state<BackupRecord[]>([]);
  let backupOpen = $state(false);
  let backupName = $state('');
  let creatingBackup = $state(false);
  let deleteBackup = $state<BackupRecord | null>(null);

  async function loadBackups(): Promise<void> {
    if (!canBackups) {
      backups = [];
      return;
    }
    await fetchList<BackupRecord>('backups', '/backups', (rows) => (backups = rows));
  }
  // A backup that is being made is looked at again until it is ready.
  const backupBusy = (b: BackupRecord) => b.status === 'creating' || b.status === 'pending' || b.status === 'running';
  const backupsRunning = $derived(backups.some(backupBusy));
  $effect(() => {
    if (!backupsRunning) return;
    const timer = setInterval(() => void loadBackups(), 4000);
    return () => clearInterval(timer);
  });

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

  const BACKUP_WORD: Record<string, string> = { ready: 'Ready', completed: 'Ready', failed: 'Failed', creating: 'Being made', pending: 'Being made', running: 'Being made' };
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
  /** Schedules run on the clock of whoever saved them last, through summer and winter time. */
  const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  let schedCron = $state('0 4 * * *');
  let schedAction = $state<ScheduleRecord['action']>('backup');
  let schedCommand = $state('');
  let schedKeep = $state(String(DEFAULT_KEEP));
  let schedEnabled = $state(true);
  let savingSchedule = $state(false);
  let deleteSchedule = $state<ScheduleRecord | null>(null);

  async function loadSchedules(): Promise<void> {
    if (!canSchedules) {
      schedules = [];
      return;
    }
    await fetchList<ScheduleRecord>('schedules', '/schedules', (rows) => (schedules = rows));
  }

  function editSchedule(sc: ScheduleRecord | null): void {
    scheduleId = sc?.id ?? null;
    schedName = sc?.name ?? '';
    schedCron = sc?.cronExpr ?? '0 4 * * *';
    schedAction = sc?.action ?? 'backup';
    schedCommand = typeof sc?.payload?.command === 'string' ? sc.payload.command : '';
    schedKeep = String(sc?.action === 'backup' ? keepOf(sc.payload) : DEFAULT_KEEP);
    schedEnabled = sc?.enabled ?? true;
    scheduleDrawer = true;
  }

  async function saveSchedule(): Promise<void> {
    if (!schedName.trim()) return;
    savingSchedule = true;
    const body = { name: schedName.trim(), cronExpr: schedCron.trim(), timezone: HERE, action: schedAction, payload: schedAction === 'command' ? { command: schedCommand.trim() } : schedAction === 'backup' ? { keep: Number(schedKeep) } : {}, enabled: schedEnabled };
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
  let deleteMod = $state<ModEntry | null>(null);
  let modInput = $state<HTMLInputElement | null>(null);

  async function loadMods(): Promise<boolean> {
    if (!running) {
      mods = [];
      return true;
    }
    return fetchList<ModEntry>('mods', '/mods', (rows) => (mods = rows));
  }

  async function uploadMods(list: File[]): Promise<void> {
    // Servers of the Bukkit family load plugins, the others mods.
    const folder = (f: File) => (f.name.endsWith('.jar') && /paper|purpur|spigot|bukkit|folia/.test(server?.templateSlug ?? '') ? 'plugins' : 'mods');
    if (await sendFiles(list, (f) => `${folder(f)}/${f.name}`))
      pushToast({ title: list.length === 1 ? `Added ${list[0]!.name}` : `Added ${list.length} files`, description: running ? 'Restart the server to load them.' : undefined, tone: 'success' });
    await loadMods();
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
    { key: 'name', label: 'File', mono: true, render: modName },
    { key: 'path', label: 'Folder', mono: true, text: (m) => m.path.split('/').slice(0, -1).join('/') || '/' },
    { key: 'size', label: 'Size', num: true, mono: true, text: (m) => formatBytes(m.size) },
    { key: 'modified', label: 'Changed', text: (m) => when(m.modified) }
  ];

  // --- Ports -----------------------------------------------------------------------------
  let portOpen = $state(false);
  let portName = $state('');
  const portOk = (v: unknown, min: number, max: number) => /^\d+$/.test(String(v ?? '').trim()) && Number(v) >= min && Number(v) <= max;
  const portMin = $derived.by(() => serverLb?.portRangeStart ?? dnsInfo?.portRangeStart ?? 25500);
  const portMax = $derived.by(() => serverLb?.portRangeEnd ?? dnsInfo?.portRangeEnd ?? 25999);
  const portReady = $derived.by(() => Boolean(portName.trim()) && portOk(portNum, 1, 65535) && (portExposure === 'internal' || !String(portExternal ?? '').trim() || portOk(portExternal, portMin, portMax)));
  let portNum = $state('25575');
  let portExternal = $state('');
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
  // Follows the server only when its route really changes, not on every refresh.
  const savedLbId = $derived(server?.loadBalancerId ?? serverLb?.id ?? '');
  $effect(() => {
    draftLbId = savedLbId;
  });
  const lbDirty = $derived(Boolean(draftLbId && draftLbId !== savedLbId));

  async function saveLoadBalancer(): Promise<void> {
    if (!server || !draftLbId || !lbDirty) return;
    savingLb = true;
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, { loadBalancerId: draftLbId });
      pushToast({ title: 'Load balancer updated', description: 'Ports and DNS records follow.', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not change load balancer', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingLb = false;
    }
  }

  function openPort(): void {
    portName = '';
    portNum = '25575';
    portExternal = '';
    portProto = 'TCP';
    portExposure = 'loadbalancer';
    portOpen = true;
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
      portExternal = '';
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
  const loadAudit = () => fetchList<AuditLogRecord>('activity', '/audit-logs?limit=50', (rows) => (audit = rows));
  const auditColumns: TableColumn<AuditLogRecord>[] = [
    { key: 'createdAt', label: 'When', text: (a) => when(a.createdAt) },
    { key: 'actorUsername', label: 'Who', text: (a) => who(a) },
    { key: 'action', label: 'What', text: (a) => actionWord(a.action) }
  ];

  const ACTION_WORDS: Record<string, string> = {
    'server.create': 'Created the server',
    'server.update': 'Changed the settings',
    'server.delete': 'Deleted the server',
    'server.reinstall': 'Reinstalled the server',
    'server.power.start': 'Started the server',
    'server.power.stop': 'Stopped the server',
    'server.power.restart': 'Restarted the server',
    'server.power.kill': 'Killed the server',
    'server.console.command': 'Sent a command',
    'server.game.update': 'Changed the game settings',
    'server.config.apply': 'Wrote the config files',
    'server.backup.create': 'Made a backup',
    'server.backup.delete': 'Deleted a backup',
    'server.schedule.create': 'Added a schedule',
    'server.schedule.update': 'Changed a schedule',
    'server.schedule.delete': 'Deleted a schedule',
    'server.port.add': 'Added a port',
    'server.port.delete': 'Removed a port',
    'server.mod.delete': 'Removed a mod',
    'server.whitelist.on': 'Turned the whitelist on',
    'server.whitelist.off': 'Turned the whitelist off',
    'server.whitelist.add': 'Added to the whitelist',
    'server.whitelist.remove': 'Removed from the whitelist',
    'server.whitelist.group.add': 'Added a group to the whitelist',
    'server.whitelist.group.remove': 'Removed a group from the whitelist',
    'server.blacklist.add': 'Added to the blacklist',
    'server.blacklist.remove': 'Removed from the blacklist',
    'server.blacklist.group.add': 'Added a group to the blacklist',
    'server.blacklist.group.remove': 'Removed a group from the blacklist',
    'server.permission.upsert': 'Shared the server',
    'server.permission.delete': 'Removed access'
  };
  /** Known actions as a sentence, others by their own words: "server.file.write" is "File write". */
  const actionWord = (a: string) =>
    ACTION_WORDS[a] ?? a.replace(/^server\./, '').replaceAll(/[._]/g, ' ').replace(/^\w/, (c) => c.toUpperCase());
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

  /** Only Minecraft has a whitelist and blacklist Halcyon can change. */
  const hasPlayers = $derived(template?.spec.spec.query?.protocol === 'minecraft');
  // Tabs somebody may not use at all are left out, instead of showing an empty list.
  const tabs = $derived<TabItem[]>([
    { value: 'console', label: 'Console' },
    ...(hasPlayers ? [{ value: 'players', label: 'Players' }] : []),
    { value: 'mods', label: 'Mods', count: mods.length || undefined },
    ...(canReadFiles || !server ? [{ value: 'files', label: 'Files' }] : []),
    ...(canBackups || !server ? [{ value: 'backups', label: 'Backups', count: backups.length || undefined }] : []),
    { value: 'settings', label: 'Settings' }
  ]);
  const sections = $derived<SubNavItem[]>([
    ...(hasPlayers ? [{ id: 'game', label: 'Game' }] : []),
    { id: 'settings', label: 'General' },
    { id: 'startup', label: 'Startup' },
    { id: 'network', label: 'Network' },
    ...(canSchedules || !server ? [{ id: 'schedules', label: 'Schedules', count: schedules.length || undefined }] : []),
    { id: 'users', label: 'Access', count: grants.length || undefined },
    { id: 'activity', label: 'Activity' }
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
    Boolean(server && (String(resCpu ?? '') !== serverCpuText(server) || String(resMem ?? '') !== serverMemText(server)))
  );
  // What the owner's contingent leaves for this server.
  let mine = $state<MyQuotasResponse | null>(null);
  $effect(() => {
    if (tab !== 'settings' || !server) return;
    void server.status;
    void server.resourceLimits;
    void api.get<MyQuotasResponse>('/quotas/me').then((q) => (mine = q)).catch(() => {});
  });
  const contingent = $derived(server && !server.quotaExempt ? quotaOf(mine, server.ownerType, server.ownerUserId ?? server.ownerGroupId) : null);
  const room = $derived(contingent && server ? roomOf(contingent, server) : null);
  const resProblem = $derived(
    server && resChanged ? tooBig({ cpu: Math.round(Number(resCpu) * 1000), mem: Math.round(Number(resMem) * 1024), disk: 0 }, room, server.status !== 'stopped') : {}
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
        title: next ? 'Does not count towards the contingent' : 'Counts towards the contingent',
        tone: 'success'
      });
    } catch (err) {
      pushToast({ title: 'Could not change it', description: errorMessage(err), tone: 'danger' });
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
        pushToast({ title: 'A server needs at least 0.1 cores and 0.25 GiB', tone: 'warning' });
        return;
      }
      if (resProblem.cpu || resProblem.mem) {
        pushToast({ title: 'That is more than your contingent has left', tone: 'warning' });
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
    const restarts = resChanged && server.status !== 'stopped';
    try {
      server = await api.patch<Server>(`/servers/${serverId}`, payload);
      rename = server.name;
      resCpu = serverCpuText(server);
      resMem = serverMemText(server);
      pushToast({
        title: 'Server settings saved',
        description: restarts ? 'The server restarts with the new size.' : undefined,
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
  /** What the message under the banner is about, in one word. */
  const STATE_CALLOUT: Partial<Record<Server['status'], { tone: 'info' | 'warning' | 'danger'; word: string }>> = {
    failed: { tone: 'danger', word: 'Failed' },
    degraded: { tone: 'warning', word: 'Problem' },
    unknown: { tone: 'warning', word: 'Unknown state' },
    starting: { tone: 'info', word: 'Starting' },
    stopping: { tone: 'info', word: 'Stopping' }
  };
  const stateCallout = $derived(server?.statusMessage ? STATE_CALLOUT[server.status] : undefined);

  const nodeOptions = $derived([{ value: '', label: 'Any node (scheduler decides)' }, ...nodes.map((n) => ({ value: n.name, label: `${n.name}${n.ready ? '' : ' (not ready)'}` }))]);
</script>

{#snippet offline(title: string, description: string)}
  <EmptyState {title} {description}>
    {#snippet action()}
      {#if canPower}<Button size="sm" icon="play" loading={acting === 'start'} onclick={() => void power('start')}>Start the server</Button>{/if}
    {/snippet}
  </EmptyState>
{/snippet}

{#snippet notLoaded(key: string, title: string, retry: () => unknown)}
  <ErrorState {title} description={loadErrors[key]} onretry={() => void retry()} />
{/snippet}

{#snippet portNameCell(p: ServerPort)}
  <span class="sd-port-name">{p.name}{#if server && gamePort(server)?.id === p.id}<Badge>Main</Badge>{/if}</span>
{/snippet}

{#snippet endpointCell(p: ServerPort)}
  {@const extPort = p.allocatedPort ?? p.externalPort ?? p.port}
  {@const host = (!server?.dnsWarning && !server?.dns?.problem && (server?.dns?.hostname || server?.dnsFqdn)) || server?.publicTarget || serverLb?.publicTarget}
  {#if p.exposure === 'internal'}
    <span class="u-muted">Not from outside</span>
  {:else if address && server && gamePort(server)?.id === p.id}
    <CopyValue value={address} />
  {:else if host}
    <CopyValue value={`${host}:${extPort}`} />
  {:else}
    <span class="u-mono">{extPort}</span>
  {/if}
{/snippet}

{#snippet modName(m: ModEntry)}<span class="sd-file" title={m.name}>{m.name}</span>{/snippet}

{#snippet backupState(b: BackupRecord)}
  <Status tone={b.status === 'ready' || b.status === 'completed' ? 'success' : b.status === 'failed' ? 'danger' : 'info'} busy={backupBusy(b)}>{BACKUP_WORD[b.status] ?? b.status}</Status>
{/snippet}

<PageGround variant="wind" strength={0.3}>
<PageLayout class={tab === 'console' ? 'sd-page sd-console-page' : 'sd-page'}>
  {#snippet header()}
    <header class="sd-head">
      <div class="sd-crumbs"><Breadcrumbs items={[{ label: 'Servers', href: '/' }, { label: server?.name ?? (error ? 'Server' : 'Loading') }]} /></div>
      {#if server}
        <ServerBanner {server} {address} startedAt={stats?.startedAt}>
          {#snippet actions()}
            {#if canPower}
              {#if running || stopping}
                <Button icon="stop" data-act="stop" loading={acting === 'stop'} disabled={stopping || Boolean(acting)} onclick={() => void power('stop')}>Stop</Button>
              {:else}
                <Button variant="primary" icon="play" data-act="start" loading={acting === 'start'} disabled={Boolean(acting)} onclick={() => void power('start')}>Start</Button>
              {/if}
              <Button icon="refresh" data-act="restart" loading={acting === 'restart'} disabled={!running || stopping || Boolean(acting)} aria-keyshortcuts="R" title="Restart (R)" onclick={() => void power('restart')}>Restart</Button>
              <Button variant="danger" disabled={!running} onclick={() => (confirm = 'kill')}>Kill</Button>
            {/if}
          {/snippet}
        </ServerBanner>
      {:else if !error}
        <div class="sd-loading" aria-busy="true"><Skeleton shape="block" height={232} /></div>
      {/if}
      {#if server || !error}<div class="sd-tabs"><Tabs items={tabs} value={inSettings ? 'settings' : tab} onchange={(v) => setTab(v === 'settings' ? sections[0]!.id : v)} /></div>{/if}
    </header>
  {/snippet}
    {#if error && !server}
      <ErrorState title="This server could not be opened" description={error} onretry={() => location.reload()}>
        {#snippet action()}<Button size="sm" variant="ghost" href="/">All servers</Button>{/snippet}
      </ErrorState>
    {:else}
    <Reveal when={error}><Callout tone="danger" word="No connection">{error} The page shows the last known state and keeps trying.</Callout></Reveal>
    <Reveal when={javaProblem}>
      <Callout tone="danger" word="Wrong Java version">
        This version of the game needs Java {javaProblem?.needs}; the server runs Java {javaProblem?.has}.
        {#snippet action()}
          {#if javaProblem?.fix && canEditConfig}<Button size="sm" loading={fixingJava} onclick={() => void fixJava()}>{running && canPower ? `Switch to Java ${javaProblem.fix.java} and restart` : `Switch to Java ${javaProblem.fix.java}`}</Button>{/if}
        {/snippet}
      </Callout>
    </Reveal>
    <Reveal when={server?.clusterWarning}><Callout tone="warning" word="Cluster">{server?.clusterWarning}</Callout></Reveal>
    {#if sched && server}
      <section class="sd-wait" transition:reveal aria-labelledby="sd-wait-title">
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
          {#if showRaw}<p class="sd-wait-raw" transition:reveal>{sched.raw}</p>{/if}
        </div>
        <div class="sd-wait-do">
          {#if sched.blockers.includes('cpu') || sched.blockers.includes('memory')}
            <Button size="sm" variant="primary" onclick={() => setTab('settings')} disabled={!canEditConfig}>Make it smaller</Button>
          {:else if sched.blockers.includes('affinity')}
            <Button size="sm" variant="primary" onclick={() => setTab('startup')} disabled={!canEditConfig || !canSelectNode}>Change node</Button>
          {/if}
          {#if canPower}<Button size="sm" loading={acting === 'stop'} onclick={() => void power('stop')}>Stop trying</Button>{/if}
        </div>
      </section>
    {/if}
    <Reveal when={!sched && stateCallout}><Callout tone={stateCallout?.tone} word={stateCallout?.word}>{server?.statusMessage}</Callout></Reveal>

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
          disabledText={!canConsoleRead ? 'You may not read this console' : !canConsole ? 'You can read but not send commands' : running ? 'Connecting…' : 'Server is offline'}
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
              {#if server && gameVersion(server, stats)}<div><dt>Version</dt><dd title={gameVersion(server, stats)}>{gameVersion(server, stats)}</dd></div>{/if}
              {#if running && stats?.game}
                {@const g = stats.game}
                {#if g.players != null}<div><dt>Players</dt><dd>{g.players}{g.maxPlayers ? ` of ${g.maxPlayers}` : ''}</dd></div>{/if}
                {#if g.online.length}<div><dt>Online</dt><dd class="sd-names">{g.online.join(', ')}</dd></div>{/if}
                {#if g.map}<div><dt>Map</dt><dd title={mapName(g.map)}>{mapName(g.map)}</dd></div>{/if}
                {#if g.mods}<div><dt>Mods</dt><dd>{g.mods}</dd></div>{/if}
                {#if g.description}<div><dt>Shown as</dt><dd title={g.description}>{g.description}</dd></div>{/if}
              {/if}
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
      {#if server && !canReadFiles}
        <EmptyState title="No access to the files" description="Ask the owner of this server for permission to browse its files." />
      {:else if server && !running}
        {@render offline('Files are inside the running container', 'Start the server to browse and edit them.')}
      {:else}
        <Reveal when={filesError}><Callout tone="danger" word="Files">{filesError}</Callout></Reveal>
        <input bind:this={uploadInput} type="file" multiple hidden onchange={(ev) => { const el = ev.currentTarget as HTMLInputElement; void upload(el.files ? [...el.files] : []); el.value = ''; }} />
        <FileBrowser
          {path}
          entries={kitEntries}
          loading={filesLoading || !server}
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
              <Button size="sm" icon="upload" loading={Boolean(uploading)} disabled={!running} onclick={() => uploadInput?.click()}>{uploading ?? 'Upload'}</Button>
            {/if}
          {/snippet}
          {#snippet bulk(names)}
            {#if canWriteFiles}
              <Button size="sm" icon="archive" disabled={!running} onclick={() => ((compressName = `${names.length === 1 ? names[0] : 'files'}.tar.gz`), (compressOpen = true))}>Compress</Button>
              <Button size="sm" variant="danger" disabled={!running} aria-keyshortcuts="X" onclick={() => (deleteTargets = names.map((n) => (path.endsWith('/') ? path : path + '/') + n))}>Delete {names.length}</Button>
            {/if}
          {/snippet}
        </FileBrowser>
        {#if canWriteFiles}<p class="u-muted sd-hint sd-drop">Drop files onto the list to upload them here.</p>{/if}
      {/if}
    {:else if tab === 'players'}
      <PlayerLists {serverId} {running} canEdit={canConsole} />
    {:else if tab === 'backups'}
      <div class="sd-users-head">
        <p class="u-muted">A backup is a copy of the whole volume. Make one before an update or a big change to the world.</p>
        {#if canBackups}<Button size="sm" variant="primary" icon="plus" onclick={() => ((backupName = ''), (backupOpen = true))}>Make a backup</Button>{/if}
      </div>
      {#if canSchedules && arrived.schedules}
        <AutoBackup {serverId} {schedules} here={HERE} onsaved={(u) => (schedules = schedules.some((x) => x.id === u.id) ? schedules.map((x) => (x.id === u.id ? u : x)) : [...schedules, u])} onedit={editSchedule} onshowall={() => setTab('schedules')} />
      {:else if canSchedules && loadErrors.schedules}
        {@render notLoaded('schedules', 'Automatic backups could not be loaded', loadSchedules)}
      {/if}
      {#if loadErrors.backups && !backups.length}{@render notLoaded('backups', 'Backups could not be loaded', loadBackups)}{:else}
      <Table columns={backupColumns} rows={backups} loading={!arrived.backups} skeletonRows={3} rowKey={(b) => b.id}>
        {#snippet rowActions(b)}
          {#if canBackups}<Button size="sm" variant="ghost" disabled={backupBusy(b)} onclick={() => (deleteBackup = b)}>Delete</Button>{/if}
        {/snippet}
        {#snippet empty()}
          <EmptyState title="No backups yet" description={canSchedules ? 'Make one now, or turn on automatic backups.' : 'Make one before an update or a big change.'} />
        {/snippet}
      </Table>
      {/if}
    {:else if tab === 'mods'}
      {#if server && !running}
        {@render offline('Mods are inside the running container', 'Start the server to see, add or remove mods and plugins.')}
      {:else}
        <input bind:this={modInput} type="file" accept=".jar,.zip" multiple hidden onchange={(ev) => { const el = ev.currentTarget as HTMLInputElement; if (el.files?.length) void uploadMods([...el.files]); el.value = ''; }} />
        <div class="sd-users-head">
          <p class="u-muted">Mods and plugins in <span class="u-mono">/mods</span> and <span class="u-mono">/plugins</span>. New ones load on the next restart.</p>
          <div class="sd-row">
            <RefreshButton size="sm" onrefresh={loadMods}>Refresh</RefreshButton>
            {#if canMods}<Button size="sm" variant="primary" icon="upload" loading={Boolean(uploading)} disabled={!running} onclick={() => modInput?.click()}>{uploading ?? 'Add mod or plugin'}</Button>{/if}
          </div>
        </div>
        {#if loadErrors.mods && !mods.length}{@render notLoaded('mods', 'Mods could not be loaded', loadMods)}{:else}
        <Table columns={modColumns} rows={mods} loading={!arrived.mods} skeletonRows={3} rowKey={(m) => m.path}>
          {#snippet rowActions(m)}
            {#if canMods}<Button size="sm" variant="ghost" disabled={!running} onclick={() => (deleteMod = m)}>Remove</Button>{/if}
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No mods or plugins" description="Add .jar or .zip files here, or drop them into the folder under Files." />
          {/snippet}
        </Table>
        {/if}
      {/if}
    {:else if inSettings}
      <div class="sd-settings">
        <SubNav items={sections} active={tab} orientation={wide.current ? 'vertical' : 'horizontal'} onchange={setTab} />
        <div class="sd-section">
    {#if tab === 'game' && server}
      <GameSettings {server} {running} canEdit={canEditConfig} canRestart={canPower} restarting={acting === 'restart'} savingPicture={savingBanner} onrestart={() => void power('restart')} onpicture={(f) => void savePicture(f, 'icon')} />
    {:else if tab === 'schedules'}
      <div class="sd-users-head">
        <p class="u-muted">Let Halcyon restart, back up or run a command on its own, for example every night at 4.</p>
        {#if canSchedules}<Button size="sm" variant="primary" icon="plus" onclick={() => editSchedule(null)}>New schedule</Button>{/if}
      </div>
      {#if loadErrors.schedules && !schedules.length}
        {@render notLoaded('schedules', 'Schedules could not be loaded', loadSchedules)}
      {:else if !arrived.schedules}
        <ListSkeleton rows={2} />
      {:else if schedules.length}
        <ul class="sd-sched">
          {#each schedules as sc (sc.id)}
            <li>
              <button type="button" class="sd-sched-main" disabled={!canSchedules} onclick={() => editSchedule(sc)}>
                <strong>{sc.name}</strong>
                <span class="u-muted">{ACTIONS.find((a) => a.value === sc.action)?.label}{sc.action === 'command' && typeof sc.payload.command === 'string' ? `: ${sc.payload.command}` : ''} · {describeCron(sc.cronExpr)}{sc.timezone && sc.timezone !== HERE ? ` (${sc.timezone})` : ''}</span>
                <span class="u-muted sd-sched-last">{sc.lastRunAt ? `Last ran ${when(sc.lastRunAt)}` : 'Has not run yet'}</span>
              </button>
              <Switch checked={sc.enabled} disabled={!canSchedules} label={sc.enabled ? 'On' : 'Paused'} onchange={(on) => void toggleSchedule(sc, on)} />
            </li>
          {/each}
        </ul>
      {:else}
        <EmptyState title="Nothing planned" description="A nightly backup is a good first schedule." />
      {/if}
    {:else if tab === 'startup' && server}
      <div class="sd-startup">
        <Card title="Startup command" description="Variables are filled in when the container starts.">
          <pre class="sd-cmd sd-card-body u-mono">{startupCommand || 'The template has no startup command.'}</pre>
        </Card>
        {#if imageOptions.length > 1}
          <Card title="Runtime" description="The version the game runs on; a change applies on the next start.">
            <div class="sd-card-body sd-grid-2"><Select bind:value={image} label={imageOptions.every((o) => javaOf(o.value)) ? 'Java version' : 'Image'} options={imageOptions} hint={image} disabled={!canEditConfig} /></div>
          </Card>
        {/if}
        <Card title="Variables" description="Set by the template; changes apply on the next start.">
          {#snippet aside()}
            {#if canEditConfig}<Button size="sm" disabled={!running} loading={applyingConfig} onclick={() => void applyConfig()}>Write config files</Button>{/if}
          {/snippet}
          <div class="sd-card-body">
          <KeyValueEditor bind:rows={variables} keyLabel="Variable" valueLabel="Value" editableKeys={isAdmin()} disabled={!canEditConfig} />
          {#if lockedVariables.length}
            <div class="sd-locked">
              <KeyValue items={lockedVariables} />
            </div>
          {/if}
          </div>
        </Card>
        <Card title="Placement" description="Which node the server runs on.">
          <div class="sd-card-body sd-grid-2">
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
          <div class="sd-card-body"><CodeEditor value={yaml} language="yaml" readonly height="280px" label="Rendered Kubernetes YAML" /></div>
        </Card>
      </div>
    {:else if tab === 'network' && server}
      {#if dnsInfo}
        <ServerAddress {server} info={dnsInfo} canEdit={canEditConfig} onsaved={(s) => (server = s)}>
          {#snippet route()}
            {#if loadBalancers.length > 1}
              <Select
                aria-label="Load balancer"
                bind:value={draftLbId}
                disabled={!canEditConfig || savingLb}
                options={loadBalancers.map((lb) => ({ value: lb.id, label: `${lb.name}, ports ${lb.portRangeStart} to ${lb.portRangeEnd}` }))}
              />
            {:else}
              {serverLb?.name ?? server?.loadBalancerName ?? 'None'}
            {/if}
          {/snippet}
        </ServerAddress>
      {/if}
      <Section title="Ports">
        {#snippet aside()}
          <span class="sd-port-tools">
            {#if server?.ports.some((p) => p.exposure === 'internal')}
              <Switch label="Show internal ports" checked={showInternal} onchange={(v) => (showInternal = v)} />
            {/if}
            {#if canEditConfig}<Button size="sm" icon="plus" onclick={openPort}>Add port</Button>{/if}
          </span>
        {/snippet}
        <Table columns={portColumns} rows={server.ports.filter((p) => showInternal || p.exposure !== 'internal')} rowKey={(p) => p.id}>
          {#snippet rowActions(p)}
            {#if canEditConfig}<Button size="sm" variant="ghost" onclick={() => (deletePort = p)}>Remove</Button>{/if}
          {/snippet}
          {#snippet empty()}This server exposes no ports.{/snippet}
        </Table>
      </Section>
    {:else if tab === 'users'}
      <Reveal when={loadErrors.users}><Callout tone="danger" word="Not loaded">{loadErrors.users}</Callout></Reveal>
      <ResourceAccess
        title="Server access"
        description={`${server?.ownerName ? `${server.ownerName} owns this server` : 'The owner'}${server?.ownerName ? ' and' : ''} may do everything.${canShare ? ' Others can do what you allow here.' : ' Only people with that right can add others.'}`}
        addLabel="Add user or group"
        drawerTitle="Server access"
        drawerDescription="Choose who gets access and how much."
        grants={grantRows}
        principals={sharePrincipals}
        rolePresets={shareRolePresets}
        permissions={availableSharePerms}
        canManage={canShare}
        loading={!arrived.users && !loadErrors.users}
        emptyTitle="Only the owner has access"
        emptyDescription="Share it with a person or a group."
        onsave={saveResourceGrant}
        onremove={removeResourceGrant}
      />
    {:else if tab === 'activity'}
      <div class="sd-users-head">
        <p class="u-muted">Who started, changed or backed up this server, newest first.</p>
        <RefreshButton size="sm" onrefresh={loadAudit}>Refresh</RefreshButton>
      </div>
      <FilterBar fields={auditFields} bind:filters={auditFilters} bind:search={auditQuery} searchPlaceholder="Search who or what" summary={auditRows.length === audit.length ? `${audit.length} ${audit.length === 1 ? 'entry' : 'entries'}` : `${auditRows.length} of ${audit.length}`} />
      {#if loadErrors.activity && !audit.length}{@render notLoaded('activity', 'The activity could not be loaded', loadAudit)}{:else}
      <Table columns={auditColumns} rows={auditRows} loading={!arrived.activity} rowKey={(a) => a.id}>
        {#snippet empty()}
          <EmptyState title={audit.length ? 'No entry matches' : 'Nothing recorded yet'} description={audit.length ? 'Change the search or remove a filter.' : 'Power actions, edits and backups show up here.'} />
        {/snippet}
      </Table>
      {/if}
    {:else if tab === 'settings' && server}
      <div class="sd-startup">
        <Card title="Name and picture" description="The picture shows on Home and on this page for everyone who can see the server.">
          <div class="sd-card-body">
            <Input bind:value={rename} label="Name" disabled={!canEditConfig} />
            {#if canEditConfig}
              <div class="sd-inline">
                <span class="sd-icon"><ServerIcon {server} /></span>
                <input hidden type="file" bind:this={iconPicker} accept="image/jpeg,image/png,image/webp" onchange={(e) => {
                  const file = e.currentTarget.files?.[0];
                  e.currentTarget.value = '';
                  if (file) void savePicture(file, 'icon');
                }} />
                <Button icon="upload" disabled={savingBanner} onclick={() => iconPicker?.click()}>Change icon</Button>
                {#if server.iconRevision}<Button variant="ghost" disabled={savingBanner} onclick={() => void savePicture(null, 'icon')}>Reset icon</Button>{/if}
              </div>
            {/if}
            {#if server.bannerRevision || canEditConfig}
            <div class="sd-picture">
              {#if server.bannerRevision}
                <img class="sd-banner" src={'/api/v1/servers/' + server.id + '/banner?v=' + server.bannerRevision} alt="Current server banner" />
              {/if}
              {#if canEditConfig}
                <input hidden type="file" bind:this={bannerPicker} accept="image/jpeg,image/png,image/webp" onchange={(e) => {
                  const file = e.currentTarget.files?.[0];
                  e.currentTarget.value = '';
                  if (file) void savePicture(file);
                }} />
                <div class="sd-inline">
                  <Button icon="upload" loading={savingBanner} onclick={() => bannerPicker?.click()}>Change banner</Button>
                  {#if server.bannerRevision}<Button variant="ghost" disabled={savingBanner} onclick={() => void savePicture(null)}>Back to the game's picture</Button>{/if}
                  <span class="u-muted sd-hint">PNG, JPEG or WebP up to 12 MB</span>
                </div>
              {/if}
            </div>
            {/if}
          </div>
        </Card>
        <Card title="Resources" description="What the server may use. Kubernetes reserves part of it on a node; a bigger server needs a node with that much free.">
          <div class="sd-card-body">
          <Reveal when={server.quotaExempt && !isAdmin()}>
            <Callout tone="info" word="Fixed size">This server does not count towards the contingent, so an administrator sets its size.</Callout>
          </Reveal>
          <div class="sd-grid-2">
            <Input bind:value={resCpu} label="CPU (cores)" type="number" step="0.5" min="0.1" mono error={resProblem.cpu} hint={room && Number.isFinite(room.total.cpu) ? `Your contingent has ${coresOf(room.total.cpu)}` : undefined} disabled={!canEditConfig || (server.quotaExempt && !isAdmin())} />
            <Input bind:value={resMem} label="Memory (GiB)" type="number" step="0.5" min="0.25" mono error={resProblem.mem} hint={room && Number.isFinite(room.total.mem) ? `Your contingent has ${bytesOf(room.total.mem * 1024 ** 2)}` : undefined} disabled={!canEditConfig || (server.quotaExempt && !isAdmin())} />
          </div>
          <p class="sd-res-note">
            Reserves {coresOf(need.cpu)} and {bytesOf(need.mem)} on its node{#if roomiest}; the roomiest node has {coresOf(roomiest.cpu)} and {bytesOf(roomiest.mem)} free{/if}.
          </p>
          {#if isAdmin()}
            <Switch
              label="Outside the contingent"
              description="What this server uses is not taken from the contingent of its owner. Only administrators can change its size."
              checked={Boolean(server.quotaExempt)}
              onchange={(v) => void toggleQuotaExempt(v)}
            />
          {/if}
          </div>
        </Card>
        <Card title="Details">
          <div class="sd-card-body"><KeyValue
            items={[
              { label: 'Server ID', value: server.id, mono: true, copy: true },
              { label: 'Image', value: server.image || 'Template default', mono: true },
              { label: 'Runtime', value: server.runtime, mono: true },
              { label: 'Namespace', value: server.k8sNamespace, mono: true },
              { label: 'Volume', value: `${server.storageSizeGi} GiB on ${server.storageClass}` },
              { label: 'Limits', value: `${formatCores(server.resourceLimits.cpuLimit)}, ${formatMemory(server.resourceLimits.memoryLimit)} memory` },
              { label: 'Created', value: when(server.createdAt) }
            ]}
          /></div>
        </Card>
        <Card title="Reinstall" description="Runs the template's setup again. Files it creates are replaced; the volume and your worlds stay.">
          <div class="sd-card-body"><Button disabled={!(canEditConfig || canPower)} onclick={() => (confirm = 'reinstall')}>Reinstall {server.name}</Button></div>
        </Card>
        <Card title="Delete server" description="Removes the pod, its volume with all files, and the ports. This cannot be undone.">
          <div class="sd-card-body"><Button variant="danger" disabled={!canDelete} aria-keyshortcuts="X" title="Delete (X)" onclick={() => (confirm = 'delete')}>Delete {server.name}</Button></div>
        </Card>
      </div>
    {/if}
        </div>
      </div>
    {/if}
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
        ondiscard={() => (draftLbId = savedLbId)}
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
</PageGround>

<Drawer
  bind:open={() => Boolean(editing) && !discardEdit, (next) => { if (!next) closeEditor(); }}
  title={editing?.path ?? ''}
  description={!canWriteFiles ? 'You can read this file but not change it.' : editDirty ? 'Not saved yet. Ctrl+S saves.' : 'Ctrl+S saves.'}
  size="xl"
>
  {#if editing}
    <CodeEditor bind:value={editing.content} language={languageOf(editing.path)} readonly={!canWriteFiles} height="calc(100vh - 200px)" label={editing.path} onsave={() => void saveFile()} />
  {/if}
  {#snippet footer()}
    <Button variant="ghost" onclick={closeEditor}>Close</Button>
    <Button variant="primary" loading={savingFile} disabled={!canWriteFiles || !editDirty} onclick={() => void saveFile()}>Save</Button>
  {/snippet}
</Drawer>

<ConfirmDialog
  open={discardEdit}
  title="Close without saving?"
  description={`Your changes to ${editing?.path ?? 'the file'} are lost.`}
  confirmLabel="Close without saving"
  cancelLabel="Keep editing"
  tone="danger"
  onclose={() => (discardEdit = false)}
  onconfirm={() => ((discardEdit = false), (editing = null))}
/>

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
    <p class="u-muted sd-hint">End the name with .tar.gz or, if the container can make them, .zip.</p>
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
    <Reveal when={schedAction === 'command'}><Input bind:value={schedCommand} label="Command" placeholder="say Restarting in 5 minutes" mono /></Reveal>
    <Reveal when={schedAction === 'backup'}><Select bind:value={schedKeep} label="Keep" options={keepOptions(Number(schedKeep))} hint="Older automatic backups are deleted. Backups you make yourself stay." /></Reveal>
    <CronInput bind:value={schedCron} label="When" />
    <Switch bind:checked={schedEnabled} label="On" description="Paused schedules stay saved but do not run." />
  </div>
  {#snippet footer()}
    {#if scheduleId}<Button variant="ghost" onclick={() => ((deleteSchedule = schedules.find((x) => x.id === scheduleId) ?? null), (scheduleDrawer = false))}>Delete</Button>{/if}
    <span class="u-spacer"></span>
    <Button variant="ghost" onclick={() => (scheduleDrawer = false)}>Cancel</Button>
    <Button variant="primary" disabled={!schedName.trim() || (schedAction === 'command' && !schedCommand.trim())} loading={savingSchedule} onclick={() => void saveSchedule()}>Save</Button>
  {/snippet}
</Drawer>

<Drawer open={portOpen} title="Add port" description="Another way in, for example RCON or a voice chat plugin." size="md" onclose={() => (portOpen = false)}>
  <div class="sd-grant">
    <div class="sd-grid-2">
      <Input bind:value={portName} label="Name" placeholder="rcon" mono />
      <Input bind:value={portNum} label="Container port" inputmode="numeric" mono error={portOk(portNum, 1, 65535) ? undefined : 'From 1 to 65535.'} />
    </div>
    <div class="sd-grid-2">
      <Select value={portProto} label="Protocol" options={[{ value: 'TCP', label: 'TCP' }, { value: 'UDP', label: 'UDP' }]} onchange={(v) => (portProto = v === 'UDP' ? 'UDP' : 'TCP')} />
      {#if isAdmin()}
        <Select value={portExposure} label="Reachable via" options={[{ value: 'loadbalancer', label: 'Load balancer' }, { value: 'nodeport', label: 'Node port' }, { value: 'hostport', label: 'Host port' }, { value: 'internal', label: 'Inside the cluster only' }]} onchange={(v) => (portExposure = v as typeof portExposure)} />
      {:else}
        <Select value={portExposure} label="Reachable via" options={[{ value: 'loadbalancer', label: 'Load balancer' }, { value: 'internal', label: 'Inside the cluster only' }]} onchange={(v) => (portExposure = v === 'internal' ? 'internal' : 'loadbalancer')} />
      {/if}
    </div>
    <Reveal when={portExposure !== 'internal'}>
      <Input
        bind:value={portExternal}
        label="External port"
        optional
        inputmode="numeric"
        mono
        placeholder="Any free one"
        error={!String(portExternal ?? '').trim() || portOk(portExternal, portMin, portMax) ? undefined : `From ${portMin} to ${portMax}.`}
        hint={`Leave empty for a free one from ${portMin} to ${portMax}`}
      />
    </Reveal>
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (portOpen = false)}>Cancel</Button>
    <Button variant="primary" loading={savingPort} disabled={!portReady} onclick={() => void addPort()}>Add port</Button>
  {/snippet}
</Drawer>

<ConfirmDialog
  open={confirm === 'kill'}
  title={`Kill ${server?.name ?? 'server'}?`}
  description="Stops the container at once, without saving the world. Use Stop unless the server hangs."
  confirmLabel="Kill"
  tone="danger"
  onclose={() => (confirm = null)}
  loading={acting === 'kill'}
  onconfirm={() => void power('kill')}
/>
<ConfirmDialog
  open={confirm === 'delete'}
  title={`Delete ${server?.name ?? 'server'}?`}
  description="The pod, the volume with every file, and the ports are removed for good."
  confirmLabel="Delete server"
  tone="danger"
  onclose={() => (confirm = null)}
  loading={working}
  onconfirm={() => void once(deleteServer)}
/>
<ConfirmDialog
  open={deleteTargets.length > 0}
  title={deleteTargets.length === 1 ? `Delete ${deleteTargets[0]}?` : `Delete ${deleteTargets.length} items?`}
  description="Removed from the server volume. A backup brings them back."
  confirmLabel="Delete"
  tone="danger"
  onclose={() => (deleteTargets = [])}
  loading={working}
  onconfirm={() => void once(deleteFiles)}
/>
<ConfirmDialog
  open={confirm === 'reinstall'}
  title={`Reinstall ${server?.name ?? 'server'}?`}
  description="The template's setup runs again and replaces the files it creates. Worlds and the volume stay."
  confirmLabel="Reinstall"
  onclose={() => (confirm = null)}
  loading={working}
  onconfirm={() => void once(reinstall)}
/>
<ConfirmDialog
  open={Boolean(deleteBackup)}
  title={`Delete backup ${deleteBackup?.name ?? ''}?`}
  description="This copy is gone for good. The server itself is not touched."
  confirmLabel="Delete backup"
  tone="danger"
  onclose={() => (deleteBackup = null)}
  loading={working}
  onconfirm={() => void once(removeBackup)}
/>
<ConfirmDialog
  open={Boolean(deleteSchedule)}
  title={`Delete schedule ${deleteSchedule?.name ?? ''}?`}
  description="It will not run any more."
  confirmLabel="Delete"
  tone="danger"
  onclose={() => (deleteSchedule = null)}
  loading={working}
  onconfirm={() => void once(removeSchedule)}
/>
<ConfirmDialog
  open={Boolean(deleteMod)}
  title={`Remove ${deleteMod?.name ?? ''}?`}
  description="The file is deleted. The server drops it on the next restart."
  confirmLabel="Remove"
  tone="danger"
  onclose={() => (deleteMod = null)}
  loading={working}
  onconfirm={() => void once(removeMod)}
/>
<ConfirmDialog
  open={Boolean(deletePort)}
  title={`Remove port ${deletePort?.name ?? ''}?`}
  description="Nobody can connect through it any more."
  confirmLabel="Remove port"
  tone="danger"
  onclose={() => (deletePort = null)}
  loading={working}
  onconfirm={() => void once(removePort)}
/>

<style>
  .sd-head { display: flex; flex-direction: column; }
  /* Empty and failed lists sit on the same surface as the lists themselves. */
  :global(.sd-page > .u-main-body > .u-empty), .sd-section > :global(.u-empty) { border-radius: var(--radius-md); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); }
  .sd-crumbs { padding: var(--space-6) var(--s-gutter) var(--space-3); }
  .sd-tabs { margin: var(--space-5) var(--s-gutter) var(--space-6); }
  .sd-loading { margin: 0 var(--s-gutter); }
  .sd-loading :global(.u-skel) { border-radius: 18px; }
  :global(.sd-page) { position: relative; isolation: isolate; }
  .sd-icon { display: block; width: 48px; height: 48px; overflow: hidden; border-radius: var(--radius-sm); }
  .sd-banner { display: block; width: 100%; height: clamp(120px, 14vw, 200px); object-fit: cover; border-radius: var(--radius-sm); }
  .sd-picture { display: flex; flex-direction: column; gap: var(--space-3); }
  .sd-card-body { margin-top: var(--space-3); }
  .sd-card-body:not(.sd-grid-2, .sd-cmd) { display: flex; flex-direction: column; align-items: stretch; gap: var(--space-4); }
  .sd-card-body > :global(.u-btn) { align-self: flex-start; }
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
  .sd-facts .sd-names { white-space: normal; }
  .sd-settings { display: grid; grid-template-columns: 184px minmax(0, 1fr); align-items: start; gap: var(--space-6); max-width: 1180px; }
  .sd-settings > :global(.u-subnav.is-vertical) { position: sticky; top: var(--space-4); }
  .sd-section { display: flex; flex-direction: column; gap: var(--space-4); min-width: 0; }
  .sd-startup { display: flex; flex-direction: column; gap: var(--space-4); }
  .sd-cmd { margin: var(--space-3) 0 0; padding: var(--space-3); border-radius: var(--radius-sm); background: var(--bg-200); white-space: pre-wrap; word-break: break-all; font-size: 13px; }
  .sd-grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-3); }
  .sd-users-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--space-3); }
  .sd-users-head p { margin: 0; }
  .sd-inline { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-3); }
  .sd-hint { margin: 0; font-size: 12px; }
  .sd-drop { align-self: flex-start; }
  .sd-file { display: block; max-width: 420px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sd-sched { display: flex; flex-direction: column; margin: 0; padding: 0; list-style: none; box-shadow: inset 0 0 0 1px var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); }
  .sd-sched li { display: flex; align-items: center; gap: var(--space-4); padding: var(--space-3) var(--space-4); }
  .sd-sched li + li { border-top: 1px solid var(--line); }
  .sd-sched-main { flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: flex-start; gap: 2px; padding: 0; border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; }
  .sd-sched-main:disabled { cursor: default; }
  .sd-sched-main span { font-size: 13px; }
  .sd-port-tools { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-4); }
  .sd-port-name { display: inline-flex; align-items: center; gap: var(--space-2); }
  .sd-sched-last { font-size: 12px !important; }
  .sd-grant { display: flex; flex-direction: column; gap: var(--space-4); }
  .sd-compress { display: flex; flex-direction: column; gap: var(--space-3); }
  @media (max-width: 960px) {
    .sd-settings { grid-template-columns: minmax(0, 1fr); gap: var(--space-4); }
    .sd-console { flex: none; grid-template-columns: minmax(0, 1fr); grid-template-rows: 420px auto; }
    .sd-side { align-self: stretch; }
    .sd-grid-2 { grid-template-columns: 1fr; }
  }
  /* Waiting to be scheduled: a calm panel, one sentence with the numbers, actions on the right. */
  .sd-wait { display: flex; align-items: flex-start; gap: var(--space-6); margin-bottom: var(--space-4); padding: var(--space-4) var(--space-5); box-shadow: inset 0 0 0 1px var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); }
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
  .sd-res-note { margin: calc(-1 * var(--space-2)) 0 0; font-size: 12px; color: var(--ink-subtle); }
</style>
