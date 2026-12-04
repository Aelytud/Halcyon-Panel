import { apiFetch } from '../api/halcyon.js';
import type { AuthMe, NodesResponse } from '../types/halcyon.js';

let me = $state<AuthMe | null>(null);
let oidcEnabled = $state<boolean>(false);
let clusterSummary = $state<string>('k8s');
let clusterAlert = $state<string | undefined>(undefined);

export async function loadShellState(): Promise<void> {
  try {
    const cfg = await apiFetch<{ oidc_enabled?: boolean }>('/api/v1/auth/config');
    oidcEnabled = Boolean(cfg.oidc_enabled);
  } catch {
    oidcEnabled = false;
  }

  try {
    me = await apiFetch<AuthMe>('/api/v1/auth/me');
  } catch {
    me = null;
  }

  try {
    const nodes = await apiFetch<NodesResponse>('/api/v1/nodes');
    if (nodes.cluster_connected) {
      const ready = nodes.nodes.filter((n) => n.ready).length;
      clusterSummary = `${ready}/${nodes.nodes.length} nodes ready`;
      clusterAlert = ready < nodes.nodes.length ? 'node degraded' : undefined;
    } else {
      clusterSummary = 'cluster offline';
      clusterAlert = undefined;
    }
  } catch {
    clusterSummary = 'api unreachable';
  }
}

export function getMeState(): AuthMe | null {
  return me;
}

export function clearMeState(): void {
  me = null;
}

export function isOidcEnabled(): boolean {
  return oidcEnabled;
}

export function getClusterSummary(): string {
  return clusterSummary;
}

export function getClusterAlert(): string | undefined {
  return clusterAlert;
}
