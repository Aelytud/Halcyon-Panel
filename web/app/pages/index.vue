<script setup lang="ts">
import type { Server } from '~/composables/useHalcyonApi'
import { statusTone } from '~/composables/useHalcyonApi'

const { apiFetch } = useHalcyonApi()
const { pushToast } = useToast()

const servers = ref<Server[]>([])
const loading = ref(true)
const error = ref<string | null>(null)
const filter = ref('')
const selectedId = ref<string | null>(null)
const busyId = ref<string | null>(null)
const killTarget = ref<Server | null>(null)

async function loadServers() {
  loading.value = true
  error.value = null
  try {
    servers.value = await apiFetch<Server[]>('/api/v1/servers')
    if (!selectedId.value && servers.value.length > 0) {
      selectedId.value = servers.value[0]?.id ?? null
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to load servers'
  } finally {
    loading.value = false
  }
}

onMounted(loadServers)

const filtered = computed(() => {
  const q = filter.value.trim().toLowerCase()
  if (!q) return servers.value
  return servers.value.filter(
    s =>
      s.name.toLowerCase().includes(q) ||
      s.template_slug.toLowerCase().includes(q) ||
      (s.owner_name || '').toLowerCase().includes(q) ||
      (s.preferred_node || '').toLowerCase().includes(q)
  )
})

const selected = computed(
  () => filtered.value.find(s => s.id === selectedId.value) ?? filtered.value[0] ?? null
)

const runningCount = computed(
  () => servers.value.filter(s => s.status === 'running').length
)

const metaStrip = computed(() => [
  { value: servers.value.length, label: 'servers' },
  {
    value: runningCount.value,
    label: 'running',
    tone: runningCount.value > 0 ? ('success' as const) : undefined
  }
])

useHotkeys([
  {
    combo: 'j',
    label: 'Next server',
    group: 'Navigation',
    handler: () => {
      const list = filtered.value
      if (!list.length) return
      const idx = list.findIndex(s => s.id === selected.value?.id)
      selectedId.value = list[(idx + 1) % list.length]?.id ?? null
    }
  },
  {
    combo: 'k',
    label: 'Previous server',
    group: 'Navigation',
    handler: () => {
      const list = filtered.value
      if (!list.length) return
      const idx = list.findIndex(s => s.id === selected.value?.id)
      selectedId.value = list[(idx - 1 + list.length) % list.length]?.id ?? null
    }
  }
])

function formatPorts(srv: Server): string {
  const pub = srv.ports.filter(p => p.exposure !== 'internal')
  if (!pub.length) return 'internal'
  return pub.map(p => `${p.port}/${p.protocol}`).join(', ')
}

function formatNode(srv: Server): string {
  if (srv.active_node) return srv.active_node
  if (srv.preferred_node) return `${srv.preferred_node} (${srv.scheduling_mode})`
  return 'auto'
}

async function sendPower(srv: Server, action: 'start' | 'stop' | 'restart' | 'kill') {
  busyId.value = srv.id
  try {
    const res = await apiFetch<Server>(`/api/v1/servers/${srv.id}/power`, {
      method: 'POST',
      body: JSON.stringify({ action })
    })
    const idx = servers.value.findIndex(item => item.id === srv.id)
    if (idx >= 0) servers.value[idx] = res
    pushToast({ title: `${srv.name}: ${action}`, tone: 'info' })
  } catch (err) {
    const msg = err instanceof Error ? err.message : 'Power action failed'
    error.value = msg
    pushToast({ title: 'Power action failed', detail: msg, tone: 'danger' })
  } finally {
    busyId.value = null
    killTarget.value = null
  }
}
</script>

<template>
  <div style="display: flex; flex: 1; min-width: 0; min-height: 0">
    <div class="u-main-col">
      <KPageHeader
        :breadcrumbs="[{ label: 'Workloads' }]"
        title="Servers"
        description="Kubernetes game servers and virtual machines scoped to your Authentik user and group memberships."
        :meta="metaStrip"
      >
        <template #actions>
          <KButton size="sm" icon="refresh" @click="loadServers">Refresh</KButton>
          <KButton size="sm" variant="primary" shortcut="g n" @click="navigateTo('/servers/new')">
            New server
          </KButton>
        </template>
      </KPageHeader>

      <div class="u-main-body">
        <div class="u-toolbar">
          <KInput v-model="filter" icon="search" placeholder="Filter by name, template, owner, node..." hotkey="/" />
        </div>

        <div v-if="error" class="u-callout">
          <span class="u-callout-word"><KStatus tone="danger">Error</KStatus></span>
          <span class="u-callout-text">{{ error }}</span>
        </div>

        <div v-if="!loading && filtered.length === 0" class="u-empty">
          <p class="u-empty-text">
            <span class="u-empty-title">No servers found.</span>
            Create a server from a built-in YAML template or import a Pterodactyl egg to deploy on Kubernetes.
          </p>
          <div class="u-empty-action">
            <KButton size="sm" variant="primary" @click="navigateTo('/servers/new')">New server</KButton>
            <KButton size="sm" @click="navigateTo('/templates')">Browse templates</KButton>
          </div>
        </div>

        <div v-else class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Template</th>
                <th>Runtime</th>
                <th>Owner</th>
                <th>Node</th>
                <th>Ports</th>
                <th>State</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="srv in filtered"
                :key="srv.id"
                class="is-clickable"
                :class="{ 'is-selected': selected?.id === srv.id }"
                @click="selectedId = srv.id"
                @dblclick="navigateTo(`/servers/${srv.id}`)"
              >
                <td><span class="u-name">{{ srv.name }}</span></td>
                <td class="is-mono">{{ srv.template_slug }}</td>
                <td class="is-mono">{{ srv.runtime }}</td>
                <td>{{ srv.owner_name || srv.owner_type }} ({{ srv.owner_type }})</td>
                <td class="is-mono">{{ formatNode(srv) }}</td>
                <td class="is-mono">{{ formatPorts(srv) }}</td>
                <td>
                  <KStatus :tone="statusTone(srv.status)">{{ srv.status }}</KStatus>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>
    </div>

    <KInspector
      v-if="selected"
      :title="selected.name"
      :subtitle="`${selected.runtime} · ${selected.template_slug} · ${selected.k8s_namespace}`"
    >
      <template #status>
        <KStatus :tone="statusTone(selected.status)">{{ selected.status }}</KStatus>
      </template>

      <template #actions>
        <KButton size="sm" icon="terminal" @click="navigateTo(`/servers/${selected.id}`)">Open</KButton>
        <KButton
          v-if="selected.status === 'stopped'"
          size="sm"
          variant="primary"
          :disabled="busyId === selected.id"
          @click="sendPower(selected, 'start')"
        >
          Start
        </KButton>
        <KButton
          v-else
          size="sm"
          :disabled="busyId === selected.id"
          @click="sendPower(selected, 'stop')"
        >
          Stop
        </KButton>
        <KButton
          size="sm"
          variant="ghost"
          :disabled="busyId === selected.id"
          @click="sendPower(selected, 'restart')"
        >
          Restart
        </KButton>
        <KButton
          v-if="selected.status !== 'stopped'"
          size="sm"
          variant="danger"
          :disabled="busyId === selected.id"
          @click="killTarget = selected"
        >
          Kill
        </KButton>
      </template>

      <div class="u-section">
        <h2 class="u-section-title">Placement &amp; Storage</h2>
        <dl class="u-kv">
          <dt>Owner</dt>
          <dd>{{ selected.owner_name || selected.owner_type }} ({{ selected.owner_type }})</dd>
          <dt>Scheduling</dt>
          <dd class="is-mono">{{ selected.scheduling_mode }}</dd>
          <dt>Preferred node</dt>
          <dd class="is-mono">{{ selected.preferred_node || 'auto' }}</dd>
          <dt>Active node</dt>
          <dd class="is-mono">{{ selected.active_node || 'pending' }}</dd>
          <dt>Storage</dt>
          <dd class="is-mono">{{ selected.storage_size_gi }} GiB · {{ selected.storage_class }}</dd>
          <dt>Limits</dt>
          <dd class="is-mono">{{ selected.resource_limits.cpu_limit }} / {{ selected.resource_limits.memory_limit }}</dd>
        </dl>
      </div>

      <div class="u-section">
        <h2 class="u-section-title">Ports</h2>
        <dl class="u-kv">
          <template v-for="p in selected.ports" :key="p.id">
            <dt>{{ p.name }} ({{ p.exposure }})</dt>
            <dd class="is-mono">
              {{ p.external_ip ? `${p.external_ip}:` : '' }}{{ p.external_port || p.port }}/{{ p.protocol }}
            </dd>
          </template>
        </dl>
      </div>
    </KInspector>

    <KConfirmDialog
      :open="Boolean(killTarget)"
      :title="`Force kill ${killTarget?.name || 'server'}?`"
      description="Immediately terminates the StatefulSet pod without a graceful save."
      confirm-label="Force kill"
      tone="danger"
      :loading="Boolean(killTarget && busyId === killTarget.id)"
      @close="killTarget = null"
      @confirm="killTarget && sendPower(killTarget, 'kill')"
    />
  </div>
</template>
