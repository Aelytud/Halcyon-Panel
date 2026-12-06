import { createSession } from "@aelytud/kronos-ui";
import { api } from "../api/client.js";
import type { Access, NodesResponse } from "../types/halcyon.js";

/** The signed-in user (`/api/v1/auth/*`, shared by every Kronos app). */
export const session = createSession(api);

let access = $state<Access | null>(null);
let clusterSummary = $state<string>("k8s");
let clusterAlert = $state<string | undefined>(undefined);

/** Halcyon RBAC of the current user (`GET /api/v1/access`): roles, permissions, groups. */
export function getAccess(): Access | null {
  return access;
}

export async function loadShellState(): Promise<void> {
  const user = await session.load();
  if (!user) return;

  try {
    access = await api.get<Access>("/access");
  } catch {
    access = null;
  }

  try {
    const nodes = await api.get<NodesResponse>("/nodes");
    if (nodes.clusterConnected) {
      const ready = nodes.nodes.filter((n) => n.ready).length;
      clusterSummary = `${ready}/${nodes.nodes.length} nodes ready`;
      clusterAlert = ready < nodes.nodes.length ? "node degraded" : undefined;
    } else {
      clusterSummary = "cluster offline";
      clusterAlert = undefined;
    }
  } catch {
    clusterSummary = "api unreachable";
  }
}

export function getClusterSummary(): string {
  return clusterSummary;
}

export function getClusterAlert(): string | undefined {
  return clusterAlert;
}
