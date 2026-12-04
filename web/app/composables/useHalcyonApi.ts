export interface AuthMe {
  user_id: string
  username: string
  email?: string | null
  group_ids: string[]
  group_names: string[]
  role_names: string[]
  permissions: string[]
  is_admin: boolean
}

export interface ServerPort {
  id: string
  server_id: string
  name: string
  port: number
  protocol: 'TCP' | 'UDP'
  exposure: 'loadbalancer' | 'nodeport' | 'hostport' | 'internal'
  external_ip?: string | null
  external_port?: number | null
}

export interface ResourceLimits {
  cpu_request: string
  memory_request: string
  cpu_limit: string
  memory_limit: string
}

export interface Server {
  id: string
  name: string
  slug: string
  template_id: string
  template_slug: string
  runtime: 'k8s-pod' | 'kubevirt' | 'proxmox'
  owner_type: 'user' | 'group'
  owner_user_id?: string | null
  owner_group_id?: string | null
  owner_name?: string | null
  preferred_node?: string | null
  scheduling_mode: 'preferred' | 'pinned'
  k8s_namespace: string
  storage_class: string
  storage_size_gi: number
  env_vars: Record<string, string>
  resource_limits: ResourceLimits
  status: 'stopped' | 'starting' | 'running' | 'degraded' | 'failed' | 'unknown'
  active_node?: string | null
  ports: ServerPort[]
  created_at: string
  updated_at: string
  cluster_warning?: string | null
}

export interface TemplateVariable {
  key: string
  label: string
  description: string
  default: string
  rules: string
  userEditable: boolean
}

export interface TemplatePort {
  name: string
  port: number
  protocol: 'TCP' | 'UDP'
  exposure: 'loadbalancer' | 'nodeport' | 'hostport' | 'internal'
}

export interface GameTemplateSpec {
  apiVersion: string
  kind: string
  metadata: {
    id: string
    name: string
    category: string
    source: string
    description: string
  }
  spec: {
    runtime: 'k8s-pod' | 'kubevirt' | 'proxmox'
    image: { default: string; alternatives: string[] }
    startup: { command: string }
    ports: TemplatePort[]
    storage: { storageClass: string; sizeGi: number; mountPath: string }
    resources: {
      requests: { cpu: string; memory: string }
      limits: { cpu: string; memory: string }
    }
    variables: TemplateVariable[]
  }
}

export interface TemplateRecord {
  id: string
  slug: string
  name: string
  category: string
  source: string
  yaml_spec: string
  spec: GameTemplateSpec
  created_at: string
  updated_at: string
}

export interface ClusterNode {
  name: string
  ready: boolean
  roles: string[]
  labels: Record<string, string>
  cpu_capacity: string
  memory_capacity: string
  kubelet_version?: string | null
  os_image?: string | null
}

export interface NodesResponse {
  cluster_connected: boolean
  message?: string | null
  nodes: ClusterNode[]
}

export interface Role {
  id: string
  name: string
  description?: string | null
  permissions: string[]
}

export interface Group {
  id: string
  authentik_group_name: string
  display_name: string
  synced_at: string
}

export interface UserSummary {
  id: string
  username: string
  email?: string | null
  display_name?: string | null
}

export interface AuthentikRoleMapping {
  id: string
  authentik_group_name: string
  role_id: string
  role_name?: string | null
}

export interface FileEntry {
  name: string
  path: string
  is_dir: boolean
  size: number
  modified?: string | null
}

export function statusTone(status: string): 'success' | 'warning' | 'danger' | 'info' | null {
  switch (status.toLowerCase()) {
    case 'running':
    case 'ready':
      return 'success'
    case 'starting':
      return 'info'
    case 'degraded':
      return 'warning'
    case 'failed':
    case 'notready':
      return 'danger'
    default:
      return null
  }
}

export function useHalcyonApi() {
  async function apiFetch<T>(path: string, init?: RequestInit): Promise<T> {
    const res = await fetch(path, {
      credentials: 'include',
      headers: {
        'Content-Type': 'application/json',
        ...(init?.headers || {})
      },
      ...init
    })

    if (!res.ok) {
      let msg = `${res.status} ${res.statusText}`
      try {
        const body = await res.json()
        if (body?.message) msg = body.message
        else if (body?.error) msg = body.error
      } catch {
        // ignore JSON parse errors on non-JSON responses
      }
      throw new Error(msg)
    }

    return (await res.json()) as T
  }

  async function logout(): Promise<void> {
    await apiFetch('/api/v1/auth/logout', { method: 'POST' })
  }

  function consoleWsUrl(serverId: string): string {
    if (!import.meta.client) return ''
    const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:'
    return `${proto}//${window.location.host}/api/v1/servers/${serverId}/console`
  }

  return { apiFetch, logout, consoleWsUrl }
}
