<script lang="ts">
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import {
    AreaChart,
    Badge,
    Button,
    Callout,
    Card,
    ChartPanel,
    Checkbox,
    CodeBlock,
    ConfirmDialog,
    CopyValue,
    CronInput,
    Dialog,
    EmptyState,
    FileBrowser,
    Icon,
    Input,
    KeyValue,
    NumberInput,
    Panel,
    Select,
    StatTile,
    Status,
    SubNav,
    Switch,
    Table,
    Terminal,
    describeCron,
    errorMessage,
    formatBytes,
    pushToast,
    type FileEntry as BrowserFileEntry,
    type MenuItem,
    type SemanticColor,
    type SubNavItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import {
    consoleWsUrl,
    downloadServerFileUrl,
    parseCpuMillicores,
    parseMemoryBytes,
    uploadServerFile
  } from '$lib/api/halcyon.js';
  import { session } from '$lib/state/session.svelte.js';
  import {
    statusTone,
    templateColor,
    templateIcon,
    type AuditLogRecord,
    type BackupRecord,
    type ClusterNode,
    type FileEntry,
    type Group,
    type ModEntry,
    type NodesResponse,
    type ScheduleRecord,
    type Server,
    type ServerPort,
    type ServerStats,
    type UserSummary
  } from '$lib/types/halcyon.js';

  interface ServerGrant {
    id: string;
    principalType: 'user' | 'group';
    principalId: string;
    principalName: string;
    permissions: string[];
  }

  type BackupRow = BackupRecord & Record<string, unknown>;
  type PortRow = ServerPort & Record<string, unknown>;
  type ModRow = ModEntry & Record<string, unknown>;
  type AuditRow = AuditLogRecord & Record<string, unknown>;

  const SERVER_GRANT_PERMS = [
    { key: 'server.view', label: 'View server' },
    { key: 'server.power', label: 'Power control' },
    { key: 'server.console.read', label: 'Read console' },
    { key: 'server.console.write', label: 'Send commands' },
    { key: 'server.files.read', label: 'Browse files' },
    { key: 'server.files.write', label: 'Edit files' },
    { key: 'server.config.edit', label: 'Startup & config' },
    { key: 'server.backups.manage', label: 'Manage backups' },
    { key: 'server.schedules.manage', label: 'Manage schedules' },
    { key: 'server.mods.manage', label: 'Manage mods' }
  ];

  const serverId = $derived(String(page.params.id ?? ''));

  const canPower = $derived(session.can('server.power'));
  const canDelete = $derived(session.can('server.delete'));
  const canEditConfig = $derived(session.can('server.config.edit'));
  const canReadFiles = $derived(session.can('server.files.read') || session.isAdmin);
  const canWriteFiles = $derived(session.can('server.files.write') || session.isAdmin);

  let server = $state<Server | null>(null);
  let nodes = $state<ClusterNode[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let activeTab = $state('console');

  // Power / Settings dialogs
  let confirmDeleteOpen = $state(false);
  let confirmKillOpen = $state(false);
  let confirmReinstallOpen = $state(false);
  let deletingServer = $state(false);
  let reinstalling = $state(false);

  // Console + Live telemetry
  let logLines = $state<string[]>([]);
  let cmdHistory = $state<string[]>([]);
  let wsConnected = $state(false);
  let socket: WebSocket | null = null;
  let stats = $state<ServerStats | null>(null);
  let cpuSamples = $state<number[]>([]);
  let memSamples = $state<number[]>([]);
  let sampleLabels = $state<string[]>([]);

  // Files state (UI path uses leading "/", API uses relative "")
  let currentPath = $state('/');
  let files = $state<FileEntry[]>([]);
  let filesLoading = $state(false);
  let selectedFiles = $state<string[]>([]);
  let editingFilePath = $state<string | null>(null);
  let editingContent = $state('');
  let savingFile = $state(false);
  let fileMessage = $state<string | null>(null);
  let deleteFileTargets = $state<string[]>([]);
  let newEntryDialogOpen = $state<'file' | 'dir' | null>(null);
  let newEntryName = $state('');
  let renameTarget = $state<FileEntry | null>(null);
  let renameValue = $state('');
  let compressDialogOpen = $state(false);
  let compressDest = $state('archive.zip');
  let fileUploadInput = $state<HTMLInputElement | null>(null);

  // Backups
  let backups = $state<BackupRecord[]>([]);
  let backupsLoading = $state(false);
  let backupDialogOpen = $state(false);
  let backupName = $state('');
  let creatingBackup = $state(false);
  let deleteBackupTarget = $state<BackupRecord | null>(null);

  // Schedules
  let schedules = $state<ScheduleRecord[]>([]);
  let schedulesLoading = $state(false);
  let selectedScheduleId = $state<string | null>(null);
  let schedName = $state('');
  let schedCron = $state('0 4 * * *');
  let schedAction = $state<ScheduleRecord['action']>('backup');
  let schedCommand = $state('');
  let schedEnabled = $state(true);
  let savingSchedule = $state(false);
  let deleteScheduleTarget = $state<ScheduleRecord | null>(null);

  // Mods & Plugins
  let mods = $state<ModEntry[]>([]);
  let modsLoading = $state(false);
  let deleteModTarget = $state<ModEntry | null>(null);
  let modUploadInput = $state<HTMLInputElement | null>(null);

  // Network ports
  let addPortOpen = $state(false);
  let newPortName = $state('extra');
  let newPortNum = $state(25575);
  let newPortProto = $state<'TCP' | 'UDP'>('TCP');
  let newPortExposure = $state<'loadbalancer' | 'nodeport' | 'hostport' | 'internal'>('loadbalancer');
  let savingPort = $state(false);
  let deletePortTarget = $state<ServerPort | null>(null);

  // Startup / config
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let envVars = $state<Record<string, string>>({});
  let renderedYaml = $state('');
  let savingConfig = $state(false);
  let applyingConfig = $state(false);

  // Sub-Users
  let grants = $state<ServerGrant[]>([]);
  let users = $state<UserSummary[]>([]);
  let syncedGroups = $state<Group[]>([]);
  let grantType = $state<'user' | 'group'>('user');
  let grantTargetId = $state('');
  let grantPerms = $state<string[]>(['server.view', 'server.console.read']);
  let savingGrant = $state(false);

  // Activity / Audit logs
  let auditLogs = $state<AuditLogRecord[]>([]);
  let auditLoading = $state(false);

  const srvAccent = $derived(server ? templateColor(server.templateSlug) : 'sky');
  const srvIcon = $derived(server ? templateIcon(server.templateSlug, server.runtime) : 'server');

  const cpuLimitM = $derived(server ? parseCpuMillicores(server.resourceLimits.cpuLimit) : 0);
  const memLimitB = $derived(server ? parseMemoryBytes(server.resourceLimits.memoryLimit) : 0);

  const primaryEndpoint = $derived.by(() => {
    const p = server?.ports.find((x) => x.exposure !== 'internal') ?? server?.ports[0];
    if (!p) return null;
    return p.externalIp ? `${p.externalIp}:${p.externalPort || p.port}` : `:${p.externalPort || p.port}`;
  });

  const subNavItems = $derived<SubNavItem[]>([
    { id: 'console', label: 'Console', icon: 'terminal' },
    { id: 'files', label: 'Files', icon: 'folder-open' },
    { id: 'backups', label: 'Backups', icon: 'hard-drive', count: backups.length || undefined },
    { id: 'schedules', label: 'Schedules', icon: 'clock', count: schedules.length || undefined },
    { id: 'mods', label: 'Mods & Plugins', icon: 'layers', count: mods.length || undefined },
    { id: 'network', label: 'Network', icon: 'network', count: server?.ports.length ?? 0 },
    { id: 'startup', label: 'Startup & Config', icon: 'sliders' },
    { id: 'users', label: 'Sub-Users', icon: 'users', count: grants.length || undefined },
    { id: 'activity', label: 'Activity', icon: 'logs' },
    { id: 'settings', label: 'Settings', icon: 'settings' }
  ]);

  const nodeOptions = $derived([
    { value: '', label: 'Auto (cluster scheduler)' },
    ...nodes.map((n) => ({ value: n.name, label: `${n.name}${n.ready ? '' : ' (not ready)'}` }))
  ]);

  function toApiPath(uiPath: string): string {
    return uiPath.replace(/^\/+/, '').replace(/\/+$/, '');
  }

  function toUiPath(apiPath: string): string {
    const clean = apiPath.replace(/^\/+/, '').replace(/\/+$/, '');
    return clean ? `/${clean}` : '/';
  }

  function joinRel(baseUiPath: string, name: string): string {
    const rel = toApiPath(baseUiPath);
    return rel ? `${rel}/${name}` : name;
  }

  function isArchiveName(name: string): boolean {
    const lower = name.toLowerCase();
    return lower.endsWith('.zip') || lower.endsWith('.tar.gz') || lower.endsWith('.tgz') || lower.endsWith('.tar');
  }

  function formatTime(iso?: string | null): string {
    if (!iso) return '–';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return iso;
    return d.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
  }

  function formatUptime(startedAt?: string | null): string {
    if (!startedAt) return 'Offline';
    const ms = Date.now() - new Date(startedAt).getTime();
    if (!Number.isFinite(ms) || ms < 0) return 'Just started';
    const sec = Math.floor(ms / 1000);
    const d = Math.floor(sec / 86400);
    const h = Math.floor((sec % 86400) / 3600);
    const m = Math.floor((sec % 3600) / 60);
    if (d > 0) return `${d}d ${h}h`;
    if (h > 0) return `${h}h ${m}m`;
    return `${m}m`;
  }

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

  async function loadStats(): Promise<void> {
    if (!serverId) return;
    try {
      const res = await api.get<ServerStats>(`/servers/${serverId}/stats`);
      stats = res;
      if (res.available && res.cpuMillicores != null && res.memoryBytes != null) {
        const label = new Date().toLocaleTimeString([], {
          hour: '2-digit',
          minute: '2-digit',
          second: '2-digit'
        });
        cpuSamples = [...cpuSamples.slice(-59), res.cpuMillicores];
        memSamples = [...memSamples.slice(-59), res.memoryBytes];
        sampleLabels = [...sampleLabels.slice(-59), label];
      }
    } catch {
      // metrics server might be optional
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
      const raw = String(ev.data ?? '');
      let line = raw;
      if (raw.startsWith('{')) {
        try {
          const parsed = JSON.parse(raw) as { line?: string; data?: string; message?: string };
          line = parsed.line ?? parsed.data ?? parsed.message ?? raw;
        } catch {
          line = raw;
        }
      }
      const next = [...logLines, line];
      logLines = next.length > 1000 ? next.slice(next.length - 1000) : next;
    };
    socket = ws;
  }

  function sendConsoleCommand(cmd: string): void {
    const clean = cmd.trim();
    if (!clean || !socket || socket.readyState !== WebSocket.OPEN) return;
    socket.send(clean);
    logLines = [...logLines, `\x1b[36m> ${clean}\x1b[0m`];
  }

  async function sendPower(action: 'start' | 'stop' | 'restart' | 'kill'): Promise<void> {
    try {
      const res = await api.post<Server>(`/servers/${serverId}/power`, { action });
      server = res;
      confirmKillOpen = false;
      pushToast({ title: `Power: ${action}`, tone: action === 'stop' || action === 'kill' ? 'warning' : 'success' });
      if (action === 'start' || action === 'restart') {
        setTimeout(() => {
          connectConsole();
          void loadStats();
        }, 1200);
      } else {
        void loadStats();
      }
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    }
  }

  async function reinstallServer(): Promise<void> {
    reinstalling = true;
    try {
      const res = await api.post<Server>(`/servers/${serverId}/reinstall`, {});
      server = res;
      confirmReinstallOpen = false;
      pushToast({ title: 'Server reinstall queued', tone: 'info' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      reinstalling = false;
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

  // ---- Files ----
  async function loadFiles(apiPath = toApiPath(currentPath)): Promise<void> {
    filesLoading = true;
    fileMessage = null;
    try {
      const res = await api.get<{ path: string; entries: FileEntry[] }>(
        `/servers/${serverId}/files?path=${encodeURIComponent(apiPath)}`
      );
      currentPath = toUiPath(res.path);
      files = res.entries;
      selectedFiles = [];
    } catch (err) {
      fileMessage = errorMessage(err);
    } finally {
      filesLoading = false;
    }
  }

  const browserEntries = $derived<BrowserFileEntry[]>(
    files.map((e) => ({
      name: e.name,
      dir: e.isDir,
      size: e.size,
      modified: e.modified ?? undefined
    }))
  );

  async function openBrowserEntry(entry: BrowserFileEntry): Promise<void> {
    const raw = files.find((f) => f.name === entry.name);
    if (!raw) return;
    if (raw.isDir) {
      await loadFiles(raw.path);
      return;
    }
    try {
      const res = await api.get<{ path: string; content: string }>(
        `/servers/${serverId}/files?path=${encodeURIComponent(raw.path)}&raw=true`
      );
      editingFilePath = res.path;
      editingContent = res.content;
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function saveFile(): Promise<void> {
    if (!editingFilePath) return;
    savingFile = true;
    try {
      await api.put(`/servers/${serverId}/files`, { path: editingFilePath, content: editingContent });
      pushToast({ title: 'File saved', description: editingFilePath, tone: 'success' });
      await loadFiles(toApiPath(currentPath));
    } catch (err) {
      fileMessage = errorMessage(err);
    } finally {
      savingFile = false;
    }
  }

  async function createEntry(ev: Event): Promise<void> {
    ev.preventDefault();
    const clean = newEntryName.trim().replace(/^\/+/, '');
    if (!clean || !newEntryDialogOpen) return;
    const target = joinRel(currentPath, clean);
    try {
      if (newEntryDialogOpen === 'dir') {
        await api.post(`/servers/${serverId}/files/mkdir`, { path: target });
        pushToast({ title: `Created folder ${clean}`, tone: 'success' });
        await loadFiles(toApiPath(currentPath));
      } else {
        await api.put(`/servers/${serverId}/files`, { path: target, content: '' });
        editingFilePath = target;
        editingContent = '';
        await loadFiles(toApiPath(currentPath));
      }
      newEntryDialogOpen = null;
      newEntryName = '';
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function submitRename(ev: Event): Promise<void> {
    ev.preventDefault();
    if (!renameTarget) return;
    const clean = renameValue.trim();
    if (!clean) return;
    const dest = joinRel(currentPath, clean);
    try {
      await api.post(`/servers/${serverId}/files/rename`, { from: renameTarget.path, to: dest });
      pushToast({ title: `Renamed to ${clean}`, tone: 'success' });
      renameTarget = null;
      await loadFiles(toApiPath(currentPath));
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function submitCompress(ev: Event): Promise<void> {
    ev.preventDefault();
    if (selectedFiles.length === 0 || !compressDest.trim()) return;
    const paths = selectedFiles.map((n) => joinRel(currentPath, n));
    const dest = joinRel(currentPath, compressDest.trim());
    try {
      await api.post(`/servers/${serverId}/files/compress`, { paths, dest });
      compressDialogOpen = false;
      pushToast({ title: 'Archive created', description: dest, tone: 'success' });
      await loadFiles(toApiPath(currentPath));
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function extractEntry(entry: FileEntry): Promise<void> {
    try {
      await api.post(`/servers/${serverId}/files/extract`, {
        archive: entry.path,
        dest: toApiPath(currentPath)
      });
      pushToast({ title: `Extracted ${entry.name}`, tone: 'success' });
      await loadFiles(toApiPath(currentPath));
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  async function confirmDeleteFiles(): Promise<void> {
    if (deleteFileTargets.length === 0) return;
    try {
      for (const path of deleteFileTargets) {
        await api.delete(`/servers/${serverId}/files?path=${encodeURIComponent(path)}`);
      }
      pushToast({
        title: `Deleted ${deleteFileTargets.length} item${deleteFileTargets.length > 1 ? 's' : ''}`,
        tone: 'info'
      });
      deleteFileTargets = [];
      await loadFiles(toApiPath(currentPath));
    } catch (err) {
      fileMessage = errorMessage(err);
      deleteFileTargets = [];
    }
  }

  async function handleFileUploadList(list: File[]): Promise<void> {
    if (!canWriteFiles) return;
    fileMessage = null;
    try {
      for (const f of list) {
        const dest = joinRel(currentPath, f.name);
        await uploadServerFile(serverId, dest, f);
      }
      pushToast({ title: `Uploaded ${list.length} file${list.length > 1 ? 's' : ''}`, tone: 'success' });
      await loadFiles(toApiPath(currentPath));
    } catch (err) {
      fileMessage = errorMessage(err);
    }
  }

  function fileMenu(entry: BrowserFileEntry): MenuItem[] {
    const raw = files.find((f) => f.name === entry.name);
    if (!raw) return [];
    const items: MenuItem[] = [
      {
        label: raw.isDir ? 'Open folder' : 'Edit file',
        onSelect: () => void openBrowserEntry(entry)
      }
    ];
    if (!raw.isDir) {
      items.push({
        label: 'Download',
        onSelect: () => {
          window.open(downloadServerFileUrl(serverId, raw.path), '_blank');
        }
      });
    }
    if (!raw.isDir && isArchiveName(raw.name) && canWriteFiles) {
      items.push({
        label: 'Extract here',
        onSelect: () => void extractEntry(raw)
      });
    }
    if (canWriteFiles) {
      items.push(
        { separator: true },
        {
          label: 'Rename',
          onSelect: () => {
            renameTarget = raw;
            renameValue = raw.name;
          }
        },
        {
          label: 'Delete',
          danger: true,
          onSelect: () => {
            deleteFileTargets = [raw.path];
          }
        }
      );
    }
    return items;
  }

  // ---- Backups ----
  async function loadBackups(): Promise<void> {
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
      const created = await api.post<BackupRecord>(`/servers/${serverId}/backups`, {
        name: backupName.trim() || undefined
      });
      backups = [created, ...backups];
      backupDialogOpen = false;
      backupName = '';
      pushToast({ title: 'Backup created', description: created.name, tone: 'success' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      creatingBackup = false;
    }
  }

  async function confirmDeleteBackup(): Promise<void> {
    if (!deleteBackupTarget) return;
    try {
      await api.delete(`/servers/${serverId}/backups/${deleteBackupTarget.id}`);
      backups = backups.filter((b) => b.id !== deleteBackupTarget?.id);
      pushToast({ title: 'Backup deleted', tone: 'info' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      deleteBackupTarget = null;
    }
  }

  // ---- Schedules ----
  async function loadSchedules(): Promise<void> {
    schedulesLoading = true;
    try {
      const list = await api.get<ScheduleRecord[]>(`/servers/${serverId}/schedules`);
      schedules = list;
      if (selectedScheduleId && !list.some((s) => s.id === selectedScheduleId)) {
        selectedScheduleId = null;
      }
      if (!selectedScheduleId && list[0]) {
        selectSchedule(list[0]);
      }
    } catch {
      schedules = [];
    } finally {
      schedulesLoading = false;
    }
  }

  function selectSchedule(s: ScheduleRecord | null): void {
    if (!s) {
      selectedScheduleId = null;
      schedName = '';
      schedCron = '0 4 * * *';
      schedAction = 'backup';
      schedCommand = '';
      schedEnabled = true;
      return;
    }
    selectedScheduleId = s.id;
    schedName = s.name;
    schedCron = s.cronExpr;
    schedAction = s.action;
    schedCommand = typeof s.payload?.command === 'string' ? s.payload.command : '';
    schedEnabled = s.enabled;
  }

  async function saveSchedule(ev: Event): Promise<void> {
    ev.preventDefault();
    if (!schedName.trim()) {
      pushToast({ title: 'Schedule name is required', tone: 'warning' });
      return;
    }
    savingSchedule = true;
    const payload = schedAction === 'command' ? { command: schedCommand.trim() } : {};
    try {
      if (selectedScheduleId) {
        const updated = await api.patch<ScheduleRecord>(
          `/servers/${serverId}/schedules/${selectedScheduleId}`,
          { name: schedName.trim(), cronExpr: schedCron.trim(), action: schedAction, payload, enabled: schedEnabled }
        );
        schedules = schedules.map((s) => (s.id === updated.id ? updated : s));
        pushToast({ title: 'Schedule updated', tone: 'success' });
      } else {
        const created = await api.post<ScheduleRecord>(`/servers/${serverId}/schedules`, {
          name: schedName.trim(),
          cronExpr: schedCron.trim(),
          action: schedAction,
          payload,
          enabled: schedEnabled
        });
        schedules = [...schedules, created];
        selectedScheduleId = created.id;
        pushToast({ title: 'Schedule created', tone: 'success' });
      }
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      savingSchedule = false;
    }
  }

  async function confirmDeleteSchedule(): Promise<void> {
    if (!deleteScheduleTarget) return;
    try {
      await api.delete(`/servers/${serverId}/schedules/${deleteScheduleTarget.id}`);
      schedules = schedules.filter((s) => s.id !== deleteScheduleTarget?.id);
      if (selectedScheduleId === deleteScheduleTarget.id) selectSchedule(null);
      pushToast({ title: 'Schedule deleted', tone: 'info' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      deleteScheduleTarget = null;
    }
  }

  // ---- Mods & Plugins ----
  async function loadMods(): Promise<void> {
    modsLoading = true;
    try {
      mods = await api.get<ModEntry[]>(`/servers/${serverId}/mods`);
    } catch {
      mods = [];
    } finally {
      modsLoading = false;
    }
  }

  async function handleModUpload(list: File[]): Promise<void> {
    try {
      for (const f of list) {
        const folder = f.name.endsWith('.jar') && server?.templateSlug.includes('paper') ? 'plugins' : 'mods';
        await uploadServerFile(serverId, `${folder}/${f.name}`, f);
      }
      pushToast({ title: `Uploaded ${list.length} mod${list.length > 1 ? 's' : ''}`, tone: 'success' });
      await loadMods();
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    }
  }

  async function confirmDeleteMod(): Promise<void> {
    if (!deleteModTarget) return;
    try {
      await api.delete(`/servers/${serverId}/mods/${encodeURIComponent(deleteModTarget.name)}`);
      mods = mods.filter((m) => m.name !== deleteModTarget?.name);
      pushToast({ title: `Removed ${deleteModTarget.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      deleteModTarget = null;
    }
  }

  // ---- Network Ports ----
  async function addPort(ev: Event): Promise<void> {
    ev.preventDefault();
    savingPort = true;
    try {
      const created = await api.post<ServerPort>(`/servers/${serverId}/ports`, {
        name: newPortName.trim() || 'port',
        port: Number(newPortNum),
        protocol: newPortProto,
        exposure: newPortExposure
      });
      if (server) {
        server = { ...server, ports: [...server.ports, created] };
      }
      addPortOpen = false;
      pushToast({ title: `Added port ${created.port}/${created.protocol}`, tone: 'success' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      savingPort = false;
    }
  }

  async function confirmDeletePort(): Promise<void> {
    if (!deletePortTarget) return;
    try {
      await api.delete(`/servers/${serverId}/ports/${deletePortTarget.id}`);
      if (server) {
        server = { ...server, ports: server.ports.filter((p) => p.id !== deletePortTarget?.id) };
      }
      pushToast({ title: `Removed port ${deletePortTarget.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      deletePortTarget = null;
    }
  }

  // ---- Startup & Config ----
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
        preferredNode: preferredNode || null,
        schedulingMode,
        envVars
      });
      server = res;
      await loadYaml();
      pushToast({ title: 'Startup & config saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      savingConfig = false;
    }
  }

  async function applyConfigFiles(): Promise<void> {
    applyingConfig = true;
    try {
      const res = await api.post<{ updated: string[] }>(`/servers/${serverId}/config/apply`, {});
      const count = res.updated?.length ?? 0;
      pushToast({
        title: count > 0 ? `Updated ${count} config file${count > 1 ? 's' : ''}` : 'Config files synced',
        description: res.updated?.join(', '),
        tone: 'success'
      });
    } catch (err) {
      pushToast({ title: errorMessage(err), tone: 'danger' });
    } finally {
      applyingConfig = false;
    }
  }

  // ---- Sub-Users ----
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

  // ---- Audit Logs ----
  async function loadAuditLogs(): Promise<void> {
    auditLoading = true;
    try {
      auditLogs = await api.get<AuditLogRecord[]>(`/servers/${serverId}/audit-logs?limit=50`);
    } catch {
      auditLogs = [];
    } finally {
      auditLoading = false;
    }
  }

  $effect(() => {
    if (activeTab === 'files' && canReadFiles) void loadFiles('');
    if (activeTab === 'backups') void loadBackups();
    if (activeTab === 'schedules') void loadSchedules();
    if (activeTab === 'mods') void loadMods();
    if (activeTab === 'startup') void loadYaml();
    if (activeTab === 'users') void loadUsersAndGrants();
    if (activeTab === 'activity') void loadAuditLogs();
  });

  $effect(() => {
    void serverId;
    cpuSamples = [];
    memSamples = [];
    sampleLabels = [];
    void loadServer();
    void loadStats();
    connectConsole();
    void api
      .get<NodesResponse>('/nodes')
      .then((nres) => (nodes = nres.nodes))
      .catch(() => {});

    const timer = setInterval(() => {
      if (activeTab === 'console') void loadStats();
    }, 4000);

    return () => {
      clearInterval(timer);
      socket?.close();
      socket = null;
    };
  });

  const actionColor = (action: ScheduleRecord['action']): SemanticColor => {
    switch (action) {
      case 'start':
        return 'emerald';
      case 'restart':
        return 'amber';
      case 'stop':
        return 'rose';
      case 'command':
        return 'violet';
      case 'backup':
        return 'sky';
    }
  };

  const backupColumns: TableColumn<BackupRow>[] = [
    { key: 'name', label: 'Name', mono: true, sortable: true },
    { key: 'backend', label: 'Backend', render: backupBackendCell },
    { key: 'size', label: 'Size', num: true, mono: true, text: (r) => (r.sizeBytes ? formatBytes(r.sizeBytes) : '–') },
    { key: 'status', label: 'Status', render: backupStatusCell },
    { key: 'createdAt', label: 'Created', muted: true, text: (r) => formatTime(r.createdAt) }
  ];

  const modColumns: TableColumn<ModRow>[] = [
    { key: 'name', label: 'Filename', mono: true, sortable: true },
    { key: 'path', label: 'Path', mono: true, muted: true },
    { key: 'size', label: 'Size', num: true, mono: true, text: (r) => formatBytes(r.size) },
    { key: 'modified', label: 'Modified', muted: true, text: (r) => formatTime(r.modified) }
  ];

  const portColumns: TableColumn<PortRow>[] = [
    { key: 'name', label: 'Name', mono: true },
    { key: 'port', label: 'Target Port', num: true, mono: true },
    { key: 'protocol', label: 'Protocol', render: portProtoCell },
    { key: 'exposure', label: 'Exposure', render: portExposureCell },
    { key: 'endpoint', label: 'Public Address', render: portEndpointCell }
  ];

  const auditColumns: TableColumn<AuditRow>[] = [
    { key: 'action', label: 'Action', render: auditActionCell },
    { key: 'actor', label: 'Actor', mono: true, text: (r) => r.actorUsername || r.actorUserId || 'system' },
    { key: 'target', label: 'Target', mono: true, muted: true, text: (r) => r.targetId || r.targetType },
    { key: 'createdAt', label: 'Time', muted: true, text: (r) => formatTime(r.createdAt) }
  ];
</script>

{#snippet backupBackendCell(row: BackupRow)}
  <Badge tone="sky">{row.backend}</Badge>
{/snippet}

{#snippet backupStatusCell(row: BackupRow)}
  <Status pill tone={row.status === 'ready' || row.status === 'completed' ? 'success' : 'info'}>
    {row.status}
  </Status>
{/snippet}

{#snippet portProtoCell(row: PortRow)}
  <Badge tone={row.protocol === 'UDP' ? 'violet' : 'sky'}>{row.protocol}</Badge>
{/snippet}

{#snippet portExposureCell(row: PortRow)}
  <Badge tone={row.exposure === 'loadbalancer' ? 'emerald' : row.exposure === 'internal' ? 'neutral' : 'amber'}>
    {row.exposure}
  </Badge>
{/snippet}

{#snippet portEndpointCell(row: PortRow)}
  {@const addr = row.externalIp
    ? `${row.externalIp}:${row.externalPort || row.port}`
    : row.externalPort
      ? `:${row.externalPort}`
      : 'internal'}
  {#if addr === 'internal'}
    <span style="color: var(--ink-muted)">internal</span>
  {:else}
    <CopyValue value={addr} />
  {/if}
{/snippet}

{#snippet auditActionCell(row: AuditRow)}
  <Badge
    tone={row.action.includes('delete')
      ? 'rose'
      : row.action.includes('backup')
        ? 'sky'
        : row.action.includes('start')
          ? 'emerald'
          : 'amber'}
  >
    {row.action}
  </Badge>
{/snippet}

<div class="u-main-col">
  <header class="h-srv-header" style="--srv-c: var(--{srvAccent})">
    <div class="h-srv-ident">
      <Button size="sm" variant="ghost" icon="arrow-left" href="/">Servers</Button>
      <div class="h-srv-ico" aria-hidden="true">
        <Icon name={srvIcon} size={20} />
      </div>
      <div style="min-width: 0">
        <div class="h-srv-title-row">
          <h1 class="h-srv-title">{server?.name || 'Server'}</h1>
          {#if server}
            <Status tone={statusTone(server.status)}>
              {server.status}
            </Status>
          {/if}
        </div>
        <div class="h-srv-meta">
          {#if server}
            <span>{server.runtime}</span>
            <span>Node: <strong>{server.activeNode || server.preferredNode || 'auto'}</strong></span>
            {#if server.ownerName}
              <span>Owner: {server.ownerName}</span>
            {/if}
            {#if stats?.startedAt}
              <span>Uptime: {formatUptime(stats.startedAt)}</span>
            {/if}
          {/if}
        </div>
      </div>
    </div>

    <div class="h-srv-actions">
      {#if primaryEndpoint}
        <CopyValue value={primaryEndpoint} />
      {/if}
      {#if canPower && server}
        <Button
          size="sm"
          variant="success"
          disabled={server.status === 'running'}
          onclick={() => void sendPower('start')}
        >
          Start
        </Button>
        <Button size="sm" variant="warning" onclick={() => void sendPower('restart')}>Restart</Button>
        <Button
          size="sm"
          variant="danger"
          disabled={server.status === 'stopped'}
          onclick={() => void sendPower('stop')}
        >
          Stop
        </Button>
        <Button size="sm" variant="danger-solid" onclick={() => (confirmKillOpen = true)}>Kill</Button>
      {/if}
    </div>
  </header>

  <SubNav items={subNavItems} bind:active={activeTab} />

  <div class="u-main-body">
    {#if error}
      <Callout tone="danger" word="Error">{error}</Callout>
    {/if}
    {#if server?.clusterWarning}
      <Callout tone="warning" word="Cluster">{server.clusterWarning}</Callout>
    {/if}
    {#if server?.statusMessage}
      <Callout tone={statusTone(server.status) ?? 'info'} word="Status">{server.statusMessage}</Callout>
    {/if}

    {#if loading && !server}
      <Card title="Loading server">
        <p style="color: var(--ink-muted)">Fetching workload state and telemetry…</p>
      </Card>
    {:else if server && activeTab === 'console'}
      <div class="h-console-layout">
        <Terminal
          lines={logLines}
          bind:history={cmdHistory}
          prompt="container@halcyon~"
          placeholder="Enter console command (say, stop, list…)"
          height={450}
          disabled={!wsConnected || !session.can('server.console.write')}
          disabledText={
            !session.can('server.console.write')
              ? 'Read-only console permission'
              : server.status === 'running'
                ? 'Connecting to console stream…'
                : 'Start the server to use the interactive console'
          }
          onsubmit={sendConsoleCommand}
        />

        <div class="h-console-side">
          <StatTile
            label="CPU Usage"
            icon="cpu"
            color="sky"
            value={stats?.available && stats.cpuMillicores != null ? `${Math.round(stats.cpuMillicores)}m` : server.resourceLimits.cpuRequest}
            sub="Limit {server.resourceLimits.cpuLimit}"
            fill={stats?.available && stats.cpuMillicores != null && cpuLimitM > 0 ? Math.min(1, stats.cpuMillicores / cpuLimitM) : 0}
            trend={cpuSamples.length > 1 ? cpuSamples : undefined}
          />
          <StatTile
            label="Memory"
            icon="activity"
            color="violet"
            value={stats?.available && stats.memoryBytes != null ? formatBytes(stats.memoryBytes) : server.resourceLimits.memoryRequest}
            sub="Limit {server.resourceLimits.memoryLimit}"
            fill={stats?.available && stats.memoryBytes != null && memLimitB > 0 ? Math.min(1, stats.memoryBytes / memLimitB) : 0}
            trend={memSamples.length > 1 ? memSamples : undefined}
          />
          <StatTile
            label="Persistent Storage"
            icon="hard-drive"
            color="teal"
            value="{server.storageSizeGi} GiB"
            sub={server.storageClass}
          />
          <StatTile
            label="Container Restarts"
            icon="refresh"
            color={stats?.restartCount ? 'amber' : 'emerald'}
            value={stats?.restartCount ?? 0}
            sub={stats?.startedAt ? `Up ${formatUptime(stats.startedAt)}` : 'Not running'}
          />
        </div>
      </div>

      <div class="h-charts-2">
        <ChartPanel
          title="CPU utilization"
          description="Container CPU consumption in millicores"
          accent="sky"
          live={stats?.available ?? false}
        >
          <AreaChart
            label="CPU"
            series={[{ name: 'CPU', color: 'sky', data: cpuSamples }]}
            labels={sampleLabels}
            unit="m"
            yMin={0}
            thresholds={cpuLimitM > 0 ? [
              { value: Math.round(cpuLimitM * 0.8), label: '80% limit', tone: 'warning' },
              { value: Math.round(cpuLimitM * 0.95), label: '95% limit', tone: 'danger' }
            ] : []}
            syncGroup="halcyon-srv"
            toolbar
            exportable
            height={210}
            legend={false}
            emptyTitle="Waiting for container telemetry"
            emptyDescription={stats?.message ?? 'CPU samples stream once the server pod is running.'}
          />
        </ChartPanel>

        <ChartPanel
          title="Memory footprint"
          description="Live container working set memory"
          accent="violet"
          live={stats?.available ?? false}
        >
          <AreaChart
            label="Memory"
            series={[{ name: 'Memory', color: 'violet', data: memSamples }]}
            labels={sampleLabels}
            unit="bytes"
            yMin={0}
            thresholds={memLimitB > 0 ? [
              { value: Math.round(memLimitB * 0.8), label: '80% limit', tone: 'warning' },
              { value: Math.round(memLimitB * 0.95), label: '95% limit', tone: 'danger' }
            ] : []}
            syncGroup="halcyon-srv"
            toolbar
            exportable
            height={210}
            legend={false}
            emptyTitle="Waiting for container telemetry"
            emptyDescription={stats?.message ?? 'Memory samples stream once the server pod is running.'}
          />
        </ChartPanel>
      </div>
    {:else if server && activeTab === 'files'}
      {#if fileMessage}
        <Callout tone="warning" word="Files">{fileMessage}</Callout>
      {/if}

      <input
        bind:this={fileUploadInput}
        type="file"
        multiple
        style="display: none"
        onchange={(ev) => {
          const input = ev.currentTarget as HTMLInputElement;
          const list = input.files ? Array.from(input.files) : [];
          if (list.length > 0) void handleFileUploadList(list);
          input.value = '';
        }}
      />

      <FileBrowser
        path={currentPath}
        entries={browserEntries}
        loading={filesLoading}
        bind:selected={selectedFiles}
        rootLabel={server.slug}
        onnavigate={(next) => void loadFiles(toApiPath(next))}
        onopen={(entry) => void openBrowserEntry(entry)}
        onupload={canWriteFiles ? (list) => void handleFileUploadList(list) : undefined}
        menu={fileMenu}
      >
        {#snippet toolbar()}
          <div class="a-inline-bar">
            {#if canWriteFiles}
              <Button size="sm" variant="secondary" icon="plus" onclick={() => { newEntryName = ''; newEntryDialogOpen = 'file'; }}>
                New file
              </Button>
              <Button size="sm" variant="secondary" icon="folder-open" onclick={() => { newEntryName = ''; newEntryDialogOpen = 'dir'; }}>
                New folder
              </Button>
              <Button size="sm" variant="primary" icon="upload" onclick={() => fileUploadInput?.click()}>
                Upload
              </Button>
            {/if}
            <Button size="sm" variant="ghost" icon="refresh" onclick={() => void loadFiles(toApiPath(currentPath))}>
              Refresh
            </Button>
          </div>
        {/snippet}

        {#snippet bulk(names)}
          <div class="a-inline-bar">
            <span style="font-size: 13px; font-weight: 500">{names.length} selected</span>
            {#if canWriteFiles}
              <Button size="sm" variant="secondary" onclick={() => { compressDest = 'bundle.zip'; compressDialogOpen = true; }}>
                Compress
              </Button>
              <Button
                size="sm"
                variant="danger"
                onclick={() => {
                  deleteFileTargets = names.map((n) => joinRel(currentPath, n));
                }}
              >
                Delete selected
              </Button>
            {/if}
          </div>
        {/snippet}
      </FileBrowser>

      {#if editingFilePath !== null}
        <Panel title="Edit: {editingFilePath}">
          {#snippet aside()}
            <div class="a-inline-bar">
              <Button size="sm" variant="ghost" onclick={() => (editingFilePath = null)}>Close</Button>
              {#if canWriteFiles}
                <Button size="sm" variant="success" loading={savingFile} onclick={() => void saveFile()}>
                  Save file
                </Button>
              {/if}
            </div>
          {/snippet}
          <textarea class="a-editor-area" bind:value={editingContent}></textarea>
        </Panel>
      {/if}
    {:else if server && activeTab === 'backups'}
      <Panel title="Server backups" pill={String(backups.length)} flush={backups.length > 0}>
        {#snippet aside()}
          <Button size="sm" variant="primary" icon="plus" onclick={() => { backupName = ''; backupDialogOpen = true; }}>
            Create backup
          </Button>
        {/snippet}

        {#if backups.length === 0 && !backupsLoading}
          <div style="padding: var(--space-4)">
            <EmptyState
              title="No backups yet"
              description="Create a snapshot before upgrading server versions or editing world saves."
            >
              {#snippet action()}
                <Button variant="primary" icon="plus" onclick={() => { backupName = ''; backupDialogOpen = true; }}>
                  Create backup
                </Button>
              {/snippet}
            </EmptyState>
          </div>
        {:else}
          <Table columns={backupColumns} rows={backups as BackupRow[]} loading={backupsLoading}>
            {#snippet rowActions(row)}
              <Button size="sm" variant="danger" onclick={() => (deleteBackupTarget = row)}>Delete</Button>
            {/snippet}
          </Table>
        {/if}
      </Panel>
    {:else if server && activeTab === 'schedules'}
      <div class="h-sched-grid">
        <Panel title="Tasks" pill={String(schedules.length)}>
          {#snippet aside()}
            <Button size="sm" variant="primary" icon="plus" onclick={() => selectSchedule(null)}>
              New
            </Button>
          {/snippet}

          {#if schedules.length === 0 && !schedulesLoading}
            <EmptyState
              title="No schedules"
              description="Create a cron task to restart, back up, or run console commands automatically."
            />
          {:else}
            <div class="h-sched-list">
              {#each schedules as s (s.id)}
                <button
                  type="button"
                  class="h-sched-item"
                  class:is-on={selectedScheduleId === s.id}
                  onclick={() => selectSchedule(s)}
                >
                  <div class="h-sched-top">
                    <strong style="font-size: 13px">{s.name}</strong>
                    <Badge tone={actionColor(s.action)}>{s.action}</Badge>
                  </div>
                  <div style="display: flex; align-items: center; justify-content: space-between; font-size: 12px; color: var(--ink-muted)">
                    <span>{describeCron(s.cronExpr)}</span>
                    <Status tone={s.enabled ? 'success' : undefined}>{s.enabled ? 'on' : 'paused'}</Status>
                  </div>
                </button>
              {/each}
            </div>
          {/if}
        </Panel>

        <Card
          title={selectedScheduleId ? `Edit: ${schedName}` : 'New scheduled task'}
          description="Choose when to fire and what server action to execute."
        >
          <form class="a-form-stack" onsubmit={saveSchedule}>
            <div class="a-grid-2">
              <Input bind:value={schedName} label="Task name" placeholder="Nightly world backup" />
              <Select
                bind:value={schedAction}
                label="Action"
                options={[
                  { value: 'backup', label: 'Create backup' },
                  { value: 'restart', label: 'Restart server' },
                  { value: 'start', label: 'Start server' },
                  { value: 'stop', label: 'Stop server' },
                  { value: 'command', label: 'Console command' }
                ]}
              />
            </div>

            {#if schedAction === 'command'}
              <Input
                bind:value={schedCommand}
                label="Console command"
                placeholder="say Server restarting in 5 minutes"
              />
            {/if}

            <CronInput bind:value={schedCron} label="Cron cadence" />

            <Switch bind:checked={schedEnabled} label="Schedule enabled" description="Paused schedules remain saved without firing." />

            <div style="display: flex; align-items: center; justify-content: space-between; gap: 10px">
              {#if selectedScheduleId}
                <Button
                  size="sm"
                  variant="danger"
                  onclick={() => {
                    const target = schedules.find((x) => x.id === selectedScheduleId) ?? null;
                    deleteScheduleTarget = target;
                  }}
                >
                  Delete schedule
                </Button>
              {:else}
                <span></span>
              {/if}
              <Button type="submit" variant="primary" loading={savingSchedule}>
                {selectedScheduleId ? 'Save schedule' : 'Create schedule'}
              </Button>
            </div>
          </form>
        </Card>
      </div>
    {:else if server && activeTab === 'mods'}
      <input
        bind:this={modUploadInput}
        type="file"
        multiple
        style="display: none"
        onchange={(ev) => {
          const input = ev.currentTarget as HTMLInputElement;
          const list = input.files ? Array.from(input.files) : [];
          if (list.length > 0) void handleModUpload(list);
          input.value = '';
        }}
      />
      <Panel title="Installed mods & plugins" pill={String(mods.length)} flush={mods.length > 0}>
        {#snippet aside()}
          <div class="a-inline-bar">
            <Button size="sm" variant="primary" icon="upload" onclick={() => modUploadInput?.click()}>
              Upload mod / plugin
            </Button>
            <Button size="sm" variant="ghost" icon="refresh" onclick={() => void loadMods()}>
              Refresh
            </Button>
          </div>
        {/snippet}

        {#if mods.length === 0 && !modsLoading}
          <div style="padding: var(--space-4)">
            <EmptyState
              title="No mods or plugins detected"
              description="Upload .jar or .zip packages here, or drop them into /mods or /plugins via the File Manager."
            >
              {#snippet action()}
                <Button variant="primary" icon="upload" onclick={() => modUploadInput?.click()}>
                  Upload package
                </Button>
              {/snippet}
            </EmptyState>
          </div>
        {:else}
          <Table columns={modColumns} rows={mods as ModRow[]} loading={modsLoading}>
            {#snippet rowActions(row)}
              <Button size="sm" variant="danger" onclick={() => (deleteModTarget = row)}>Remove</Button>
            {/snippet}
          </Table>
        {/if}
      </Panel>
    {:else if server && activeTab === 'network'}
      <Panel title="Network allocations" pill={String(server.ports.length)} flush={server.ports.length > 0}>
        {#snippet aside()}
          {#if canEditConfig}
            <Button size="sm" variant="primary" icon="plus" onclick={() => (addPortOpen = true)}>
              Add port
            </Button>
          {/if}
        {/snippet}

        {#if server.ports.length === 0}
          <div style="padding: var(--space-4)">
            <EmptyState title="No ports configured" description="Expose a port to allow players to connect." />
          </div>
        {:else}
          <Table columns={portColumns} rows={server.ports as PortRow[]}>
            {#snippet rowActions(row)}
              {#if canEditConfig}
                <Button size="sm" variant="danger" onclick={() => (deletePortTarget = row)}>Remove</Button>
              {/if}
            {/snippet}
          </Table>
        {/if}
      </Panel>
    {:else if server && activeTab === 'startup'}
      <Card
        title="Startup variables & placement"
        description="Environment overrides, node scheduling, and template config regeneration."
      >
        {#snippet aside()}
          {#if canEditConfig}
            <Button size="sm" variant="secondary" icon="sliders" loading={applyingConfig} onclick={() => void applyConfigFiles()}>
              Apply config files
            </Button>
          {/if}
        {/snippet}

        <form class="a-form-stack" onsubmit={saveConfig}>
          <div class="a-grid-2">
            <Select bind:value={preferredNode} label="Preferred node" options={nodeOptions} disabled={!canEditConfig} />
            <Select
              bind:value={schedulingMode}
              label="Scheduling mode"
              options={[
                { value: 'preferred', label: 'Preferred (soft)' },
                { value: 'pinned', label: 'Pinned (strict)' }
              ]}
              disabled={!canEditConfig}
            />
          </div>

          <div class="h-vars-grid">
            {#each Object.keys(envVars).sort() as key (key)}
              <div class="h-var-card">
                <Input bind:value={envVars[key]} label={key} disabled={!canEditConfig} />
              </div>
            {/each}
          </div>

          {#if canEditConfig}
            <div style="display: flex; justify-content: flex-end; gap: 8px">
              <Button type="submit" variant="primary" loading={savingConfig}>Save & reconcile</Button>
            </div>
          {/if}
        </form>
      </Card>

      {#if renderedYaml}
        <Card title="Rendered Kubernetes manifests" description="Live resources reconciled by the Halcyon controller.">
          <CodeBlock code={renderedYaml} />
        </Card>
      {/if}
    {:else if server && activeTab === 'users'}
      <Card title="Server sub-users & groups" description="Fine-grained per-server RBAC grants.">
        <form class="a-form-stack" onsubmit={saveGrant}>
          <div class="a-grid-2">
            <Select
              bind:value={grantType}
              label="Principal type"
              options={[
                { value: 'user', label: 'User' },
                { value: 'group', label: 'Synced Authentik Group' }
              ]}
              onchange={(val) => {
                grantTargetId = val === 'user' ? (users[0]?.id ?? '') : (syncedGroups[0]?.id ?? '');
              }}
            />
            {#if grantType === 'user'}
              <Select
                bind:value={grantTargetId}
                label="User"
                options={users.map((u) => ({ value: u.id, label: u.username }))}
              />
            {:else}
              <Select
                bind:value={grantTargetId}
                label="Group"
                options={syncedGroups.map((g) => ({ value: g.id, label: g.authentikGroupName }))}
              />
            {/if}
          </div>

          <div class="a-perm-grid">
            {#each SERVER_GRANT_PERMS as p (p.key)}
              <Checkbox
                label={p.label}
                checked={grantPerms.includes(p.key)}
                onchange={(checked) => {
                  grantPerms = checked ? [...grantPerms, p.key] : grantPerms.filter((x) => x !== p.key);
                }}
              />
            {/each}
          </div>

          <div>
            <Button type="submit" variant="primary" loading={savingGrant}>Save grant</Button>
          </div>
        </form>

        {#if grants.length > 0}
          <div class="a-list-rows" style="margin-top: var(--space-4)">
            {#each grants as g (g.id)}
              <div class="a-row-item">
                <div>
                  <div class="a-row-title">
                    {g.principalName}
                    <Badge tone={g.principalType === 'group' ? 'violet' : 'sky'}>{g.principalType}</Badge>
                  </div>
                  <div class="a-row-sub">{g.permissions.join(', ')}</div>
                </div>
                <Button size="sm" variant="danger" onclick={() => void removeGrant(g.id)}>Revoke</Button>
              </div>
            {/each}
          </div>
        {/if}
      </Card>
    {:else if server && activeTab === 'activity'}
      <Panel title="Server activity log" pill={String(auditLogs.length)} flush={auditLogs.length > 0}>
        {#snippet aside()}
          <Button size="sm" variant="ghost" icon="refresh" onclick={() => void loadAuditLogs()}>
            Refresh
          </Button>
        {/snippet}

        {#if auditLogs.length === 0 && !auditLoading}
          <div style="padding: var(--space-4)">
            <EmptyState title="No recorded activity yet" description="Power actions, edits, and backups appear here." />
          </div>
        {:else}
          <Table columns={auditColumns} rows={auditLogs as AuditRow[]} loading={auditLoading} />
        {/if}
      </Panel>
    {:else if server && activeTab === 'settings'}
      <Card title="Server identity & limits">
        <KeyValue
          items={[
            { label: 'Server ID', value: server.id, mono: true, copy: true },
            { label: 'Slug', value: server.slug, mono: true, copy: true },
            { label: 'Template', value: server.templateSlug, mono: true },
            { label: 'Image', value: server.image || 'Template default', mono: true },
            { label: 'Namespace', value: server.k8sNamespace, mono: true },
            { label: 'Owner', value: `${server.ownerType}: ${server.ownerName || '–'}` },
            {
              label: 'CPU Limits',
              value: `${server.resourceLimits.cpuRequest} req / ${server.resourceLimits.cpuLimit} limit`,
              mono: true
            },
            {
              label: 'Memory Limits',
              value: `${server.resourceLimits.memoryRequest} req / ${server.resourceLimits.memoryLimit} limit`,
              mono: true
            },
            { label: 'Storage', value: `${server.storageSizeGi} Gi (${server.storageClass})`, mono: true }
          ]}
        />
      </Card>

      {#if canEditConfig || canDelete}
        <Callout tone="warning" word="Danger zone">
          Reinstalling wipes runtime files (keeping the PVC intact) and re-runs the template setup; deleting removes Kubernetes workloads and database state.
        </Callout>
        <div class="a-inline-bar">
          {#if canEditConfig}
            <Button variant="warning" loading={reinstalling} onclick={() => (confirmReinstallOpen = true)}>
              Reinstall server
            </Button>
          {/if}
          {#if canDelete}
            <Button variant="danger-solid" onclick={() => (confirmDeleteOpen = true)}>
              Delete server
            </Button>
          {/if}
        </div>
      {/if}
    {/if}
  </div>
</div>

<!-- Dialogs & Confirmations -->
<Dialog title="New {newEntryDialogOpen === 'dir' ? 'folder' : 'file'}" open={newEntryDialogOpen !== null} onclose={() => (newEntryDialogOpen = null)}>
  <form onsubmit={createEntry}>
    <Input bind:value={newEntryName} label="Name" placeholder={newEntryDialogOpen === 'dir' ? 'plugins' : 'server.properties'} />
    <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 16px">
      <Button variant="ghost" onclick={() => (newEntryDialogOpen = null)}>Cancel</Button>
      <Button type="submit" variant="primary">Create</Button>
    </div>
  </form>
</Dialog>

<Dialog title="Rename entry" open={renameTarget !== null} onclose={() => (renameTarget = null)}>
  <form onsubmit={submitRename}>
    <Input bind:value={renameValue} label="New name" />
    <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 16px">
      <Button variant="ghost" onclick={() => (renameTarget = null)}>Cancel</Button>
      <Button type="submit" variant="primary">Rename</Button>
    </div>
  </form>
</Dialog>

<Dialog title="Compress selected files" bind:open={compressDialogOpen}>
  <form onsubmit={submitCompress}>
    <Input bind:value={compressDest} label="Archive filename" placeholder="world-backup.zip" />
    <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 16px">
      <Button variant="ghost" onclick={() => (compressDialogOpen = false)}>Cancel</Button>
      <Button type="submit" variant="primary">Compress</Button>
    </div>
  </form>
</Dialog>

<Dialog title="Create backup" bind:open={backupDialogOpen}>
  <form onsubmit={createBackup}>
    <Input bind:value={backupName} label="Backup label (optional)" placeholder="pre-update" />
    <div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 16px">
      <Button variant="ghost" onclick={() => (backupDialogOpen = false)}>Cancel</Button>
      <Button type="submit" variant="success" loading={creatingBackup}>Start backup</Button>
    </div>
  </form>
</Dialog>

<Dialog title="Add port allocation" bind:open={addPortOpen}>
  <form class="a-form-stack" onsubmit={addPort}>
    <div class="a-grid-2">
      <Input bind:value={newPortName} label="Port name" placeholder="rcon" />
      <NumberInput bind:value={newPortNum} label="Port number" min={1} max={65535} />
    </div>
    <div class="a-grid-2">
      <Select bind:value={newPortProto} label="Protocol" options={[{ value: 'TCP', label: 'TCP' }, { value: 'UDP', label: 'UDP' }]} />
      <Select
        bind:value={newPortExposure}
        label="Exposure"
        options={[
          { value: 'loadbalancer', label: 'LoadBalancer' },
          { value: 'nodeport', label: 'NodePort' },
          { value: 'hostport', label: 'HostPort' },
          { value: 'internal', label: 'Internal' }
        ]}
      />
    </div>
    <div style="display: flex; justify-content: flex-end; gap: 8px">
      <Button variant="ghost" onclick={() => (addPortOpen = false)}>Cancel</Button>
      <Button type="submit" variant="primary" loading={savingPort}>Add port</Button>
    </div>
  </form>
</Dialog>

<ConfirmDialog
  bind:open={confirmKillOpen}
  title="Force kill server?"
  description="Sends SIGKILL immediately. World data in memory may be lost."
  confirmLabel="Force kill"
  tone="danger"
  onconfirm={() => void sendPower('kill')}
/>

<ConfirmDialog
  bind:open={confirmReinstallOpen}
  title="Reinstall server?"
  description="Re-runs template provisioning over the existing volume."
  confirmLabel="Reinstall"
  tone="neutral"
  loading={reinstalling}
  onconfirm={() => void reinstallServer()}
/>

<ConfirmDialog
  bind:open={confirmDeleteOpen}
  title="Delete {server?.name || 'server'}?"
  description="Permanently removes this server and its Kubernetes workloads."
  confirmLabel="Delete server"
  tone="danger"
  loading={deletingServer}
  onconfirm={() => void deleteServer()}
/>

<ConfirmDialog
  open={deleteFileTargets.length > 0}
  title="Delete {deleteFileTargets.length} selected item{deleteFileTargets.length > 1 ? 's' : ''}?"
  description={deleteFileTargets.join(', ')}
  confirmLabel="Delete"
  tone="danger"
  onconfirm={() => void confirmDeleteFiles()}
  onclose={() => (deleteFileTargets = [])}
/>

<ConfirmDialog
  open={deleteBackupTarget !== null}
  title="Delete backup?"
  description={deleteBackupTarget?.name ?? ''}
  confirmLabel="Delete backup"
  tone="danger"
  onconfirm={() => void confirmDeleteBackup()}
  onclose={() => (deleteBackupTarget = null)}
/>

<ConfirmDialog
  open={deleteScheduleTarget !== null}
  title="Delete schedule?"
  description={deleteScheduleTarget?.name ?? ''}
  confirmLabel="Delete schedule"
  tone="danger"
  onconfirm={() => void confirmDeleteSchedule()}
  onclose={() => (deleteScheduleTarget = null)}
/>

<ConfirmDialog
  open={deleteModTarget !== null}
  title="Remove mod / plugin?"
  description={deleteModTarget?.name ?? ''}
  confirmLabel="Remove"
  tone="danger"
  onconfirm={() => void confirmDeleteMod()}
  onclose={() => (deleteModTarget = null)}
/>

<ConfirmDialog
  open={deletePortTarget !== null}
  title="Remove port {deletePortTarget?.port}?"
  description="Closing {deletePortTarget?.name} will update the Kubernetes Service."
  confirmLabel="Remove port"
  tone="danger"
  onconfirm={() => void confirmDeletePort()}
  onclose={() => (deletePortTarget = null)}
/>
