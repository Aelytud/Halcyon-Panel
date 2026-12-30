import type { RailIconName, SemanticColor, Tone } from "@aelytud/kronos-ui";

/** `GET /api/v1/access` – Halcyon RBAC of the signed-in user (identity: `session.user`). */
export interface Access {
  userId: string;
  groupIds: string[];
  groupNames: string[];
  roleNames: string[];
  permissions: string[];
  isAdmin: boolean;
  hasServerGrants?: boolean;
}

export interface ServerPort {
  id: string;
  serverId: string;
  name: string;
  port: number;
  protocol: "TCP" | "UDP";
  exposure: "loadbalancer" | "nodeport" | "hostport" | "internal";
  externalIp?: string | null;
  externalPort?: number | null;
  loadBalancerId?: string | null;
  allocatedPort?: number | null;
}

export type ServerRole = "viewer" | "operator" | "co_owner" | "custom";

export interface LoadBalancerPermission {
  id: string;
  loadBalancerId: string;
  principalType: "user" | "group";
  principalId: string;
  principalName: string;
}

export interface LoadBalancer {
  id: string;
  name: string;
  slug: string;
  internalIp?: string | null;
  publicTarget?: string | null;
  portRangeStart: number;
  portRangeEnd: number;
  isDefault: boolean;
  allowAllUsers: boolean;
  enabled: boolean;
  notes?: string | null;
  allocatedPorts: number;
  permissions: LoadBalancerPermission[];
  createdAt: string;
  updatedAt: string;
}

export interface DnsDomainPermission {
  id: string;
  domainId: string;
  principalType: "user" | "group";
  principalId: string;
  principalName: string;
  allowApex: boolean;
}

export interface DnsDomain {
  directoryGroup?: string | null;
  id: string;
  zone: string;
  cloudflareZoneId?: string | null;
  isDefault: boolean;
  allowApex: boolean;
  allowAllUsers: boolean;
  publicEnabled: boolean;
  /** Subdomains no server may use, relative to the zone, with everything below them. */
  reservedNames: string[];
  canUseApex: boolean;
  permissions: DnsDomainPermission[];
  createdAt: string;
  updatedAt: string;
}

export interface NetworkingSettings {
  portRangeStart: number;
  portRangeEnd: number;
  hideInternalIps: boolean;
  cloudflareEnabled: boolean;
  unifiEnabled: boolean;
}

export interface QuotaUsage {
  cpuMillicores: number;
  memoryMib: number;
  storageGi: number;
  serverCount: number;
}

export interface PrincipalQuotaRecord {
  id?: string | null;
  principalType: "user" | "group";
  principalId: string;
  principalName: string;
  cpuMillicores?: number | null;
  memoryMib?: number | null;
  storageGi?: number | null;
  maxServers?: number | null;
  quotaDisabled: boolean;
  usage: QuotaUsage;
  updatedAt?: string | null;
}

export interface MyQuotasResponse {
  isAdmin: boolean;
  user: PrincipalQuotaRecord;
  groups: PrincipalQuotaRecord[];
}

export interface ResourceLimits {
  cpuRequest: string;
  memoryRequest: string;
  cpuLimit: string;
  memoryLimit: string;
}

export interface Server {
  bannerRevision?: string | null;
  iconRevision?: string | null;
  id: string;
  name: string;
  slug: string;
  templateId: string;
  templateSlug: string;
  runtime: "k8s-pod" | "kubevirt" | "proxmox";
  ownerType: "user" | "group";
  ownerUserId?: string | null;
  ownerGroupId?: string | null;
  ownerName?: string | null;
  preferredNode?: string | null;
  schedulingMode: "preferred" | "pinned";
  k8sNamespace: string;
  storageClass: string;
  storageSizeGi: number;
  envVars: Record<string, string>;
  resourceLimits: ResourceLimits;
  status:
    "stopped" | "starting" | "stopping" | "running" | "degraded" | "failed" | "unknown";
  statusMessage?: string | null;
  image?: string | null;
  activeNode?: string | null;
  ports: ServerPort[];
  /** Name under the DNS zone: `survival` → `survival.play.example.com`. */
  dnsName?: string | null;
  /** Also published on the internet (Cloudflare). */
  dnsPublic?: boolean;
  dnsSrvService?: string | null;
  dnsSrvPort?: string | null;
  loadBalancerId?: string | null;
  loadBalancerName?: string | null;
  dnsDomainId?: string | null;
  dnsFqdn?: string | null;
  quotaExempt?: boolean;
  /** Only on single-server responses: the name and its records. */
  dns?: ServerDns | null;
  createdAt: string;
  updatedAt: string;
  publicTarget?: string | null;
  dnsWarning?: string | null;
  clusterWarning?: string | null;
  myPermissions?: string[];
  canManageAccess?: boolean;
}

export interface DnsRecord {
  scope: "internal" | "public";
  kind: "A" | "CNAME" | "SRV";
  name: string;
  /** null while the LoadBalancer IP is not assigned yet. */
  value: string | null;
  ttl: number;
}

export interface ServerDns {
  hostname: string;
  /** What players type (hostname, or hostname:port without SRV). */
  address: string;
  records: DnsRecord[];
  problem?: string;
}

/** `GET /dns`: connected domains, defaults, and port range. */
export interface DnsInfo {
  enabled: boolean;
  zone: string;
  internal: boolean;
  public: boolean;
  domains: DnsDomain[];
  defaultDomainId?: string | null;
  portRangeStart: number;
  portRangeEnd: number;
  hideInternalIps: boolean;
  cloudflareEnabled: boolean;
  unifiEnabled: boolean;
}

export interface DnsNameCheck {
  available: boolean;
  fqdn?: string | null;
  reason?: string;
}

export interface ServerStats {
  available: boolean;
  message?: string | null;
  cpuMillicores?: number | null;
  memoryBytes?: number | null;
  restartCount: number;
  startedAt?: string | null;
  /** Missing while the game does not answer, and for games that cannot be asked. */
  game?: GameInfo | null;
}

/** What a running game says about itself, as in its own server list. */
export interface GameInfo {
  version?: string | null;
  players?: number | null;
  maxPlayers?: number | null;
  map?: string | null;
  description?: string | null;
  online: string[];
  mods?: number | null;
}

/** The version the game reports, otherwise the one chosen for it; "latest" says nothing. */
export function gameVersion(srv: Server, stats: ServerStats | null | undefined): string | null {
  if (stats?.game?.version) return stats.game.version;
  const chosen = Object.entries(srv.envVars ?? {}).find(([key]) => key === 'VERSION' || key.endsWith('_VERSION'))?.[1]?.trim();
  return chosen && /\d/.test(chosen) ? chosen : null;
}

/** "2 of 20 players", null while nobody knows. */
export function playersText(stats: ServerStats | null | undefined): string | null {
  const g = stats?.game;
  if (g?.players == null) return null;
  return g.maxPlayers ? `${g.players} of ${g.maxPlayers} players` : `${g.players} ${g.players === 1 ? 'player' : 'players'}`;
}

/** "gridmap_v2" -> "Gridmap v2" */
export function mapName(map: string): string {
  const words = map.replace(/_/g, ' ').trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

export interface BackupRecord {
  id: string;
  serverId: string;
  name: string;
  backend: string;
  snapshotName?: string | null;
  sizeBytes?: number | null;
  status: string;
  createdAt: string;
}

export interface ScheduleRecord {
  id: string;
  serverId: string;
  name: string;
  cronExpr: string;
  /** IANA time zone whose clock it follows. */
  timezone?: string;
  action: "start" | "stop" | "restart" | "command" | "backup";
  payload: Record<string, unknown>;
  enabled: boolean;
  lastRunAt?: string | null;
  createdAt: string;
}

export interface AuditLogRecord {
  id: string;
  actorUserId?: string | null;
  actorUsername?: string | null;
  action: string;
  targetType: string;
  targetId?: string | null;
  metadata: Record<string, unknown>;
  createdAt: string;
}

export interface ModEntry {
  name: string;
  path: string;
  size: number;
  modified?: string | null;
}

export interface TemplateVariable {
  key: string;
  label: string;
  description: string;
  default: string;
  rules: string;
  userEditable: boolean;
}

export interface TemplatePort {
  name: string;
  port: number;
  protocol: "TCP" | "UDP";
  exposure: "loadbalancer" | "nodeport" | "hostport" | "internal";
}

export interface GameTemplateSpec {
  apiVersion: string;
  kind: string;
  metadata: {
    id: string;
    name: string;
    category: string;
    source: string;
    description: string;
  };
  spec: {
    runtime: "k8s-pod" | "kubevirt" | "proxmox";
    image: { default: string; alternatives: string[] };
    startup: { command: string };
    ports: TemplatePort[];
    storage: { storageClass?: string | null; sizeGi: number; mountPath: string };
    resources: {
      requests: { cpu: string; memory: string };
      limits: { cpu: string; memory: string };
    };
    variables: TemplateVariable[];
    /** SRV lookup the game client does, e.g. Minecraft `_minecraft._tcp`. */
    dns?: { srv?: { service: string; port: string } | null };
    /** How the game answers questions about itself. */
    query?: { protocol: string };
  };
}

export interface TemplateRecord {
  id: string;
  slug: string;
  name: string;
  category: string;
  source: string;
  yamlSpec: string;
  spec: GameTemplateSpec;
  createdAt: string;
  updatedAt: string;
}

export interface ClusterNode {
  name: string;
  ready: boolean;
  roles: string[];
  labels: Record<string, string>;
  cpuCapacity: string;
  memoryCapacity: string;
  kubeletVersion?: string | null;
  osImage?: string | null;
  /** What the scheduler may hand out, after system reservations. */
  cpuAllocatableMilli?: number;
  memoryAllocatableBytes?: number;
  /** Sum of pod requests: decides whether another server fits. */
  cpuRequestedMilli?: number;
  memoryRequestedBytes?: number;
  /** Live use from metrics-server, when installed. */
  cpuUsageMilli?: number | null;
  memoryUsageBytes?: number | null;
  workloads?: NodeWorkload[];
  internalIp?: string | null;
  kernelVersion?: string | null;
  containerRuntime?: string | null;
  architecture?: string | null;
  /** When the node joined the cluster (RFC 3339). */
  createdAt?: string | null;
  /** When the node last turned Ready (RFC 3339). */
  readySince?: string | null;
  podsAllocatable?: number;
  ephemeralStorageCapacityBytes?: number | null;
  ephemeralStorageAllocatableBytes?: number | null;
  conditions?: NodeCondition[];
  /** `key=value:Effect` */
  taints?: string[];
}

export interface NodeCondition {
  kind: string;
  status: string;
  reason?: string | null;
  message?: string | null;
  since?: string | null;
}

export interface NodeWorkload {
  name: string;
  namespace: string;
  serverId?: string | null;
  serverSlug?: string | null;
  phase: string;
  cpuRequestMilli: number;
  memoryRequestBytes: number;
  cpuLimitMilli: number;
  memoryLimitBytes: number;
  restarts?: number;
  startedAt?: string | null;
}

export interface NodesResponse {
  clusterConnected: boolean;
  message?: string | null;
  nodes: ClusterNode[];
}

export interface Role {
  id: string;
  name: string;
  description?: string | null;
  permissions: string[];
}

export interface Group {
  id: string;
  authentikGroupName: string;
  displayName: string;
  syncedAt: string;
  members?: number | null;
}

export interface UserSummary {
  id: string;
  username: string;
  email?: string | null;
  displayName?: string | null;
  /** Whether the person may open Halcyon. */
  access?: boolean;
}

export interface AuthentikRoleMapping {
  id: string;
  authentikGroupName: string;
  roleId: string;
  roleName?: string | null;
}

export interface FileEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  modified?: string | null;
}

export function statusTone(status: string): Tone | undefined {
  switch (status.toLowerCase()) {
    case "running":
    case "ready":
    case "completed":
      return "success";
    case "starting":
    case "stopping":
      return "info";
    case "degraded":
      return "warning";
    case "failed":
    case "notready":
      return "danger";
    default:
      return undefined;
  }
}

export function gamePort(srv: Server): ServerPort | undefined {
  const ports = srv.ports.filter((p) => p.exposure !== "internal");
  return ports.find((p) => p.name === srv.dnsSrvPort)
    ?? ports.find((p) => p.exposure === "loadbalancer") ?? ports[0];
}

export function primaryAddress(srv: Server): string | null {
  const pub = gamePort(srv);
  const port = pub?.allocatedPort ?? pub?.externalPort ?? pub?.port;
  if (!srv.dnsWarning && !srv.dns?.problem) {
    if (srv.dns?.address) return srv.dns.address;
    if (srv.dnsFqdn) return !srv.dnsSrvService && port ? `${srv.dnsFqdn}:${port}` : srv.dnsFqdn;
  }
  return srv.publicTarget && port ? `${srv.publicTarget}:${port}` : null;
}

export function formatMi(mi: number): string {
  return mi >= 1024 ? `${(mi / 1024).toFixed(mi >= 10240 ? 0 : 1)} GiB` : `${Math.round(mi)} MiB`;
}

/** "3d 4h" since the pod started, or "—" while it is not running. */
export function formatUptime(startedAt?: string | null): string {
  if (!startedAt) return "";
  const sec = Math.floor((Date.now() - Date.parse(startedAt)) / 1000);
  if (!Number.isFinite(sec) || sec < 60) return sec >= 0 ? "Just started" : "";
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  return d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${m}m` : `${m}m`;
}

/** Busy states draw a spinner in Status. */
export function isTransitioning(status: string): boolean {
  return status === "starting" || status === "stopping";
}

/** Live use as a share of the server's limits, from `GET /servers/{id}/stats`. */
export interface StatsView {
  cpuPct: number | null;
  memPct: number | null;
  memoryMi: number | null;
  memoryLimitMi: number;
}

export function statsView(srv: Server, stats: ServerStats | null): StatsView {
  const cpuLimitM = parseCpuMillicores(srv.resourceLimits.cpuLimit);
  const memLimitB = parseMemoryBytes(srv.resourceLimits.memoryLimit);
  const live = Boolean(stats?.available);
  const cpu = live && stats?.cpuMillicores != null && cpuLimitM > 0 ? Math.round((stats.cpuMillicores / cpuLimitM) * 100) : null;
  const memB = live && stats?.memoryBytes != null ? stats.memoryBytes : null;
  return {
    cpuPct: cpu,
    memPct: memB != null && memLimitB > 0 ? Math.round((memB / memLimitB) * 100) : null,
    memoryMi: memB != null ? memB / 1024 ** 2 : null,
    memoryLimitMi: memLimitB / 1024 ** 2
  };
}

export function parseCpuMillicores(qty: string): number {
  const s = qty.trim();
  if (!s) return 0;
  if (s.endsWith("m")) {
    const n = Number.parseFloat(s.slice(0, -1));
    return Number.isFinite(n) ? n : 0;
  }
  const n = Number.parseFloat(s);
  return Number.isFinite(n) ? n * 1000 : 0;
}

export function parseMemoryBytes(qty: string): number {
  const s = qty.trim();
  if (!s) return 0;
  const m = s.match(/^([0-9]+(?:\.[0-9]+)?)\s*([A-Za-z]*)$/);
  if (!m) return 0;
  const n = Number.parseFloat(m[1]!);
  if (!Number.isFinite(n)) return 0;
  const mult: Record<string, number> = {
    "": 1,
    Ki: 1024,
    Mi: 1024 ** 2,
    Gi: 1024 ** 3,
    Ti: 1024 ** 4,
    Pi: 1024 ** 5,
    K: 1000,
    M: 1000 ** 2,
    G: 1000 ** 3,
    T: 1000 ** 4,
  };
  return n * (mult[m[2]!] ?? 1);
}

/** Variables whose value stays hidden until somebody asks to see it. */
export function isSecretKey(key: string): boolean {
  return /PASS|TOKEN|SECRET|KEY/.test(key);
}

export function templateColor(slugOrCategory: string): SemanticColor {
  const s = slugOrCategory.toLowerCase();
  if (s.includes("minecraft") || s.includes("paper") || s.includes("fabric") || s.includes("forge")) return "emerald";
  if (s.includes("satisfactory") || s.includes("factorio") || s.includes("beam")) return "orange";
  if (s.includes("7dtd") || s.includes("rust") || s.includes("ark")) return "rose";
  if (s.includes("valheim") || s.includes("terraria") || s.includes("palworld")) return "amber";
  if (s.includes("vm") || s.includes("ubuntu") || s.includes("debian") || s.includes("linux")) return "sky";
  if (s.includes("voice") || s.includes("teamspeak") || s.includes("discord")) return "violet";
  return "teal";
}

export function templateIcon(slugOrCategory: string, runtime?: string): RailIconName {
  if (runtime === "kubevirt" || runtime === "proxmox") return "monitor";
  const s = slugOrCategory.toLowerCase();
  if (s.includes("vm") || s.includes("ubuntu") || s.includes("debian")) return "monitor";
  if (s.includes("web") || s.includes("proxy") || s.includes("velocity")) return "globe";
  if (s.includes("db") || s.includes("postgres") || s.includes("redis")) return "database";
  return "gamepad";
}

/** A Kubernetes memory quantity for people: "32779320Ki" -> "31 GiB", "6Gi" -> "6.0 GiB". */
export function formatMemory(qty: string | null | undefined): string {
  const b = qty ? parseMemoryBytes(qty) : 0;
  return b > 0 ? formatMi(b / 1024 ** 2) : qty || "n/a";
}

/** A Kubernetes CPU quantity for people: "4000m" -> "4 cores", "500m" -> "0.5 cores". */
export function formatCores(qty: string | null | undefined): string {
  const m = qty ? parseCpuMillicores(qty) : 0;
  if (m <= 0) return qty || "n/a";
  const n = Math.round(m / 100) / 10;
  return `${n} ${n === 1 ? "core" : "cores"}`;
}

/** Millicores for people: 3500 -> "3.5 cores". */
export function coresOf(milli: number): string {
  const n = Math.round(milli / 100) / 10;
  return `${n} ${n === 1 ? "core" : "cores"}`;
}

/** Bytes for people: GiB from 1 GiB up, else MiB. */
export function bytesOf(bytes: number): string {
  return formatMi(bytes / 1024 ** 2);
}

/** A server's state in one word, the same on every page. */
export const STATUS_WORD: Record<string, string> = {
  running: 'Online',
  starting: 'Starting',
  stopping: 'Stopping',
  stopped: 'Asleep',
  degraded: 'Unhealthy',
  failed: 'Down',
  unknown: 'Unknown'
};

export type PlayerListName = "whitelist" | "blacklist";

/** `GET /api/v1/player-groups`: Minecraft players used together on several servers. */
export interface PlayerGroup {
  id: string;
  name: string;
  ownerName?: string | null;
  players: string[];
  servers: { serverId: string; serverName: string; list: PlayerListName }[];
}

export interface PlayerListView {
  /** Added one by one, without those of the groups. */
  players: string[];
  groups: { id: string; name: string; ownerName?: string | null; canEdit: boolean; players: string[] }[];
  /** The game did not take these names, or did not let go of them. */
  notAdded: string[];
  notRemoved: string[];
}

/** `GET /api/v1/servers/{id}/players` */
export interface ServerPlayers {
  supported: boolean;
  /** `null`: the game was not looked at yet. */
  whitelistOn: boolean | null;
  /** Changes the game does not have yet. */
  pending: boolean;
  checkedAt?: string | null;
  whitelist: PlayerListView;
  blacklist: PlayerListView;
}

export type GameFieldKind =
  | { type: 'number'; min: number; max: number; unit: string }
  | { type: 'text'; maxLength: number; lines: number }
  | { type: 'switch' }
  | { type: 'choice'; options: [value: string, label: string][] };

export interface GameField {
  key: string;
  label: string;
  description: string;
  group: string;
  kind: GameFieldKind;
  default: string;
  value: string;
  /** What the next start takes over. */
  wanted?: string;
}

/** `GET /api/v1/servers/{id}/game-settings` */
export interface GameSettings {
  supported: boolean;
  /** Read from the running game just now. */
  live: boolean;
  /** `null`: never read, the values are the defaults of the game. */
  seenAt: string | null;
  fields: GameField[];
}
