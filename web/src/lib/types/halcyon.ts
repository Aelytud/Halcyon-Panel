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
