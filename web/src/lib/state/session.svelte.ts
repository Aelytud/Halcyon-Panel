import { createSession, type NotificationItem } from "@aelytud/kronos-ui";
import { api } from "../api/client.js";
import { BLOCKER_TEXT, parseScheduling } from "../scheduling.js";
import type { Access, NodesResponse, Server } from "../types/halcyon.js";

/** The signed-in user (`/api/v1/auth/*`, shared by every Kronos app). */
export const session = createSession(api);

let access = $state<Access | null>(null);
let accessLoaded = $state(false);
let nodesState = $state<NodesResponse | null>(null);
let alertServers = $state<Server[]>([]);
let clusterSummary = $state<string>("k8s");
let clusterAlert = $state<string | undefined>(undefined);

/** Halcyon RBAC of the current user (`GET /api/v1/access`): roles, permissions, groups. */
export function getAccess(): Access | null {
  return access;
}

export function isAccessLoaded(): boolean {
  return accessLoaded;
}

function effectivePerms(): string[] {
  return access?.permissions ?? session.user?.permissions ?? [];
}

/** Matches backend `Actor::is_admin()` (`admin.rbac || admin.cluster || rbac.manage || *`). */
export function isAdmin(): boolean {
  if (access?.isAdmin) return true;
  const perms = effectivePerms();
  return (
    perms.includes("*") ||
    perms.includes("admin.rbac") ||
    perms.includes("admin.cluster") ||
    perms.includes("rbac.manage")
  );
}

export function hasPerm(perm: string): boolean {
  if (isAdmin()) return true;
  return effectivePerms().includes(perm);
}

export function hasAnyPerm(...perms: string[]): boolean {
  if (isAdmin()) return true;
  const held = effectivePerms();
  return perms.some((p) => held.includes(p));
}

export function canViewAccess(): boolean {
  return isAdmin() || hasAnyPerm("rbac.read", "rbac.manage");
}

export function canManageAccess(): boolean {
  return isAdmin() || hasPerm("rbac.manage");
}

export function getShellPrincipal() {
  const base = session.shellPrincipal;
  if (!base) return null;
  return { ...base, isAdmin: isAdmin() };
}

export function syncServerAlerts(servers: Server[]): void {
  alertServers = servers;
}

export function getAlertServerCount(): number {
  return alertServers.length;
}

export function getNodes() {
  return nodesState?.nodes ?? [];
}

export async function refreshNodes(): Promise<NodesResponse> {
  try {
    const nodes = await api.get<NodesResponse>("/nodes");
    nodesState = nodes;
    if (nodes.clusterConnected) {
      const ready = nodes.nodes.filter((n) => n.ready).length;
      clusterSummary = `${ready}/${nodes.nodes.length} nodes ready`;
      clusterAlert = ready < nodes.nodes.length ? "node degraded" : undefined;
    } else {
      clusterSummary = "cluster offline";
      clusterAlert = undefined;
    }
    return nodes;
  } catch (err) {
    clusterSummary = "api unreachable";
    throw err;
  }
}

export async function refreshShellAlerts(): Promise<void> {
  if (!session.user) return;
  await refreshNodes().catch(() => {});

  try {
    alertServers = await api.get<Server[]>("/servers");
  } catch {
    // Keep last known server list when polling fails transiently.
  }
}

export async function loadShellState(): Promise<void> {
  const user = session.user ?? await session.load();
  if (!user) {
    access = null;
    accessLoaded = false;
    nodesState = null;
    alertServers = [];
    clusterAlert = undefined;
    return;
  }

  try {
    access = await api.get<Access>("/access");
  } catch {
    access = null;
  } finally {
    accessLoaded = true;
  }
}

/** A server's message for the menu: the scheduler's long verdict becomes one plain sentence. */
function plainMessage(message: string | null | undefined): string | null {
  const blocker = parseScheduling(message)?.blockers[0];
  return blocker ? BLOCKER_TEXT[blocker] : (message ?? null);
}

export function getShellAlerts(): Omit<NotificationItem, "time" | "read">[] {
  const alerts: Omit<NotificationItem, "time" | "read">[] = [];
  if (nodesState && !nodesState.clusterConnected) {
    alerts.push({
      id: "cluster:offline",
      title: "Cluster offline",
      detail: nodesState.message || "Kubernetes API is not reachable.",
      tone: "warning",
      status: "Offline",
      href: "/nodes",
    });
  } else if (nodesState) {
    for (const node of nodesState.nodes) {
      if (!node.ready) {
        alerts.push({
          id: `node:${node.name}`,
          title: `Node ${node.name} is not ready`,
          detail: "Servers scheduled on this node may fail to start.",
          tone: "warning",
          status: "Not ready",
          href: "/nodes",
        });
      }
    }
  }

  for (const srv of alertServers) {
    if (srv.status === "failed" || srv.status === "degraded") {
      alerts.push({
        id: `server:${srv.id}:${srv.status}`,
        title: srv.status === "failed" ? `${srv.name} failed` : `${srv.name} is unhealthy`,
        detail:
          plainMessage(srv.statusMessage) ||
          srv.clusterWarning ||
          "Open the server to read its console.",
        tone: srv.status === "failed" ? "danger" : "warning",
        status: srv.status === "failed" ? "Down" : "Unhealthy",
        href: `/servers/${srv.id}`,
      });
    }
    if (srv.dns?.problem) {
      alerts.push({
        id: `dns:${srv.id}`,
        title: `${srv.name}: DNS not published`,
        detail: srv.dns.problem,
        tone: "warning",
        status: "DNS",
        href: `/servers/${srv.id}?tab=network`,
      });
    }
  }
  return alerts;
}

export function getClusterSummary(): string {
  return clusterSummary;
}

export function getClusterAlert(): string | undefined {
  return clusterAlert;
}
