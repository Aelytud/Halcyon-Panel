import type { Tone } from "@aelytud/kronos-ui";

/** `GET /api/v1/access` – Halcyon RBAC of the signed-in user (identity: `session.user`). */
export interface Access {
  userId: string;
  groupIds: string[];
  groupNames: string[];
  roleNames: string[];
  permissions: string[];
  isAdmin: boolean;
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
}

export interface ResourceLimits {
  cpuRequest: string;
  memoryRequest: string;
  cpuLimit: string;
  memoryLimit: string;
}

export interface Server {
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
    "stopped" | "starting" | "running" | "degraded" | "failed" | "unknown";
  activeNode?: string | null;
  ports: ServerPort[];
  createdAt: string;
  updatedAt: string;
  clusterWarning?: string | null;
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
    storage: { storageClass: string; sizeGi: number; mountPath: string };
    resources: {
      requests: { cpu: string; memory: string };
      limits: { cpu: string; memory: string };
    };
    variables: TemplateVariable[];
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
}

export interface UserSummary {
  id: string;
  username: string;
  email?: string | null;
  displayName?: string | null;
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
      return "success";
    case "starting":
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

/** `GET /api/v1/servers/{id}/stats` – live resource use of the server pod. */
export interface ServerStats {
  serverId: string;
  running: boolean;
  uptimeSec: number;
  /** 100 = one full core. */
  cpuPct: number;
  cpuLimitPct: number;
  memoryMi: number;
  memoryLimitMi: number;
  diskMi: number;
  diskLimitMi: number;
  netRxKbps: number;
  netTxKbps: number;
  players?: { online: number; max: number } | null;
}

export function primaryAddress(srv: Server): string | null {
  const pub = srv.ports.find((p) => p.exposure !== "internal") ?? srv.ports[0];
  if (!pub) return null;
  return pub.externalIp ? `${pub.externalIp}:${pub.externalPort || pub.port}` : null;
}

export function formatMi(mi: number): string {
  return mi >= 1024 ? `${(mi / 1024).toFixed(mi >= 10240 ? 0 : 1)} GiB` : `${Math.round(mi)} MiB`;
}

export function formatUptime(sec: number): string {
  if (sec <= 0) return "—";
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  return d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${m}m` : `${m}m`;
}

/** Busy states draw a spinner in Status. */
export function isTransitioning(status: string): boolean {
  return status === "starting" || status === "stopping";
}
