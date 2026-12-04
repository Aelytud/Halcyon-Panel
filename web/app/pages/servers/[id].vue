<script setup lang="ts">
import type { ClusterNode, FileEntry, NodesResponse, Server } from '~/composables/useHalcyonApi'
import { statusTone } from '~/composables/useHalcyonApi'

const route = useRoute()
const serverId = computed(() => String(route.params.id))
const { apiFetch, consoleWsUrl } = useHalcyonApi()
const { pushToast } = useToast()

const server = ref<Server | null>(null)
const nodes = ref<ClusterNode[]>([])
const loading = ref(true)
const error = ref<string | null>(null)
const activeTab = ref('console')

const confirmDeleteOpen = ref(false)
const confirmKillOpen = ref(false)
const deletingServer = ref(false)
const deleteFileTarget = ref<FileEntry | null>(null)

// Console state
const logLines = ref<string[]>([])
const commandInput = ref('')
const wsConnected = ref(false)
let socket: WebSocket | null = null
const consoleEl = ref<HTMLElement | null>(null)

// Files state
const currentPath = ref('')
const files = ref<FileEntry[]>([])
const editingFilePath = ref<string | null>(null)
const editingContent = ref('')
const fileMessage = ref<string | null>(null)

// Config & YAML state
const preferredNode = ref('')
const schedulingMode = ref<'preferred' | 'pinned'>('preferred')
const envVars = ref<Record<string, string>>({})
const renderedYaml = ref('')
const savingConfig = ref(false)

const nodeOptions = computed(() => [
  { value: '', label: 'Auto (cluster scheduler)' },
  ...nodes.value.map(n => ({ value: n.name, label: n.name }))
])

const schedulingOptions = [
  { value: 'preferred', label: 'Preferred (soft)' },
  { value: 'pinned', label: 'Pinned (required)' }
]

async function loadServer() {
  loading.value = true
  error.value = null
  try {
    const res = await apiFetch<Server>(`/api/v1/servers/${serverId.value}`)
    server.value = res
    preferredNode.value = res.preferred_node || ''
    schedulingMode.value = res.scheduling_mode
    envVars.value = { ...res.env_vars }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to load server'
  } finally {
    loading.value = false
  }
}

function connectConsole() {
  if (!import.meta.client) return
  if (socket) socket.close()
  const ws = new WebSocket(consoleWsUrl(serverId.value))
  ws.onopen = () => {
    wsConnected.value = true
  }
  ws.onclose = () => {
    wsConnected.value = false
  }
  ws.onmessage = (ev) => {
    logLines.value.push(String(ev.data))
    if (logLines.value.length > 500) {
      logLines.value.splice(0, logLines.value.length - 500)
    }
    nextTick(() => {
      if (consoleEl.value) {
        consoleEl.value.scrollTop = consoleEl.value.scrollHeight
      }
    })
  }
  socket = ws
}

function sendConsoleCommand() {
  const cmd = commandInput.value.trim()
  if (!cmd || !socket || socket.readyState !== WebSocket.OPEN) return
  socket.send(cmd)
  logLines.value.push(`> ${cmd}`)
  commandInput.value = ''
}

async function sendPower(action: 'start' | 'stop' | 'restart' | 'kill') {
  try {
    const res = await apiFetch<Server>(`/api/v1/servers/${serverId.value}/power`, {
      method: 'POST',
      body: JSON.stringify({ action })
    })
    server.value = res
    confirmKillOpen.value = false
    pushToast({ title: `Power: ${action}`, tone: 'info' })
    if (action === 'start' || action === 'restart') {
      setTimeout(connectConsole, 1000)
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Power action failed'
  }
}

async function deleteServer() {
  deletingServer.value = true
  try {
    await apiFetch(`/api/v1/servers/${serverId.value}`, { method: 'DELETE' })
    confirmDeleteOpen.value = false
    pushToast({ title: 'Server deleted', tone: 'info' })
    await navigateTo('/')
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Delete failed'
  } finally {
    deletingServer.value = false
  }
}

async function loadFiles(path = currentPath.value) {
  fileMessage.value = null
  try {
    const res = await apiFetch<{ path: string; entries: FileEntry[] }>(
      `/api/v1/servers/${serverId.value}/files?path=${encodeURIComponent(path)}`
    )
    currentPath.value = res.path
    files.value = res.entries
  } catch (err) {
    fileMessage.value = err instanceof Error ? err.message : 'Failed to list files'
  }
}

async function openEntry(entry: FileEntry) {
  if (entry.is_dir) {
    await loadFiles(entry.path)
    return
  }
  try {
    const res = await apiFetch<{ path: string; content: string }>(
      `/api/v1/servers/${serverId.value}/files?path=${encodeURIComponent(entry.path)}&raw=true`
    )
    editingFilePath.value = res.path
    editingContent.value = res.content
  } catch (err) {
    fileMessage.value = err instanceof Error ? err.message : 'Failed to read file'
  }
}

async function saveFile() {
  if (!editingFilePath.value) return
  try {
    await apiFetch(`/api/v1/servers/${serverId.value}/files`, {
      method: 'PUT',
      body: JSON.stringify({
        path: editingFilePath.value,
        content: editingContent.value
      })
    })
    fileMessage.value = `Saved ${editingFilePath.value}`
    pushToast({ title: 'File saved', detail: editingFilePath.value, tone: 'success' })
  } catch (err) {
    fileMessage.value = err instanceof Error ? err.message : 'Failed to save file'
  }
}

async function confirmDeleteFile() {
  if (!deleteFileTarget.value) return
  const path = deleteFileTarget.value.path
  try {
    await apiFetch(`/api/v1/servers/${serverId.value}/files?path=${encodeURIComponent(path)}`, {
      method: 'DELETE'
    })
    deleteFileTarget.value = null
    await loadFiles(currentPath.value)
    pushToast({ title: `Deleted ${path}`, tone: 'info' })
  } catch (err) {
    fileMessage.value = err instanceof Error ? err.message : 'Failed to delete file'
    deleteFileTarget.value = null
  }
}

async function loadYaml() {
  try {
    const res = await apiFetch<{ yaml: string }>(`/api/v1/servers/${serverId.value}/yaml`)
    renderedYaml.value = res.yaml
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed loading YAML'
  }
}

async function saveConfig() {
  savingConfig.value = true
  try {
    const res = await apiFetch<Server>(`/api/v1/servers/${serverId.value}`, {
      method: 'PATCH',
      body: JSON.stringify({
        preferred_node: preferredNode.value,
        scheduling_mode: schedulingMode.value,
        env_vars: envVars.value
      })
    })
    server.value = res
    await loadYaml()
    pushToast({ title: 'Configuration saved', tone: 'success' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed updating config'
  } finally {
    savingConfig.value = false
  }
}

watch(activeTab, (tab) => {
  if (tab === 'files') loadFiles('')
  if (tab === 'configuration') loadYaml()
})

onMounted(async () => {
  await loadServer()
  connectConsole()
  try {
    const nres = await apiFetch<NodesResponse>('/api/v1/nodes')
    nodes.value = nres.nodes
  } catch {
    // ignore offline nodes
  }
})

onUnmounted(() => {
  if (socket) socket.close()
})
</script>

<template>
  <div class="u-main-col">
    <KPageHeader
      :title="server?.name || 'Server'"
      :description="server ? `${server.runtime} · ${server.template_slug} · ${server.k8s_namespace}` : undefined"
      :breadcrumbs="[{ label: 'Servers', to: '/' }, { label: server?.name || serverId }]"
    >
      <template #actions>
        <KStatus v-if="server" :tone="statusTone(server.status)">{{ server.status }}</KStatus>
        <KButton size="sm" @click="sendPower('start')">Start</KButton>
        <KButton size="sm" @click="sendPower('stop')">Stop</KButton>
        <KButton size="sm" @click="sendPower('restart')">Restart</KButton>
        <KButton size="sm" variant="danger" @click="confirmKillOpen = true">Kill</KButton>
        <KButton size="sm" variant="danger" @click="confirmDeleteOpen = true">Delete</KButton>
      </template>
      <template #tabs>
        <KTabs
          v-model="activeTab"
          :items="[
            { value: 'console', label: 'Console' },
            { value: 'files', label: 'Files' },
            { value: 'configuration', label: 'Configuration' },
            { value: 'network', label: 'Network' }
          ]"
        />
      </template>
    </KPageHeader>

    <div class="u-main-body">
      <div v-if="loading && !server" class="u-empty">
        <p class="u-empty-text">Loading server…</p>
      </div>

      <div v-if="error" class="u-callout">
        <span class="u-callout-word"><KStatus tone="danger">Error</KStatus></span>
        <span class="u-callout-text">{{ error }}</span>
      </div>

      <div v-if="server?.cluster_warning" class="u-callout">
        <span class="u-callout-word"><KStatus tone="warning">Cluster</KStatus></span>
        <span class="u-callout-text">{{ server.cluster_warning }}</span>
      </div>

      <!-- Console Tab -->
      <section v-if="activeTab === 'console'" class="u-section">
        <div class="u-section-head">
          <h2 class="u-section-title">Live Console</h2>
          <span class="u-section-aside u-mono">{{ wsConnected ? 'connected' : 'disconnected' }}</span>
        </div>

        <div class="a-console-wrap">
          <div ref="consoleEl" class="a-console-body">
            <span v-if="logLines.length === 0" class="u-muted">Waiting for console output…</span>
            <span v-for="(line, idx) in logLines" :key="idx" class="a-console-line">{{ line }}</span>
          </div>
          <form class="a-console-input-row" @submit.prevent="sendConsoleCommand">
            <span class="a-console-prompt">&gt;</span>
            <input
              v-model="commandInput"
              type="text"
              class="a-console-input"
              placeholder="Send command to stdin (e.g. say hello, stop)…"
            />
            <KButton type="submit" size="sm">Send</KButton>
          </form>
        </div>
      </section>

      <!-- Files Tab -->
      <section v-else-if="activeTab === 'files'" class="u-section">
        <div class="u-toolbar">
          <KButton
            v-if="currentPath"
            size="sm"
            @click="loadFiles(currentPath.split('/').slice(0, -1).join('/'))"
          >
            Up
          </KButton>
          <span class="u-mono u-muted">/{{ currentPath }}</span>
          <span class="u-spacer" />
          <KButton size="sm" icon="refresh" @click="loadFiles(currentPath)">Refresh</KButton>
        </div>

        <div v-if="fileMessage" class="u-callout">
          <span class="u-callout-word"><KStatus tone="info">Files</KStatus></span>
          <span class="u-callout-text">{{ fileMessage }}</span>
        </div>

        <div v-if="editingFilePath" class="u-section">
          <div class="u-section-head">
            <h2 class="u-section-title u-mono">{{ editingFilePath }}</h2>
            <div style="display: flex; gap: 8px;">
              <KButton size="sm" variant="ghost" @click="editingFilePath = null">Close</KButton>
              <KButton size="sm" variant="primary" @click="saveFile">Save file</KButton>
            </div>
          </div>
          <textarea v-model="editingContent" class="a-editor-area" />
        </div>

        <div v-else class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Type</th>
                <th class="is-num">Size</th>
                <th>Modified</th>
                <th class="is-num">Action</th>
              </tr>
            </thead>
            <tbody>
              <tr v-if="files.length === 0">
                <td colspan="5" class="u-table-empty">Directory is empty or pod is stopped.</td>
              </tr>
              <tr
                v-for="entry in files"
                :key="entry.path"
                class="is-clickable"
                @click="openEntry(entry)"
              >
                <td class="is-mono">{{ entry.name }}</td>
                <td class="u-muted">{{ entry.is_dir ? 'dir' : 'file' }}</td>
                <td class="is-num is-mono">{{ entry.is_dir ? '–' : entry.size }}</td>
                <td class="is-mono u-muted">{{ entry.modified || '–' }}</td>
                <td class="is-num" @click.stop>
                  <KButton size="sm" variant="ghost" @click="deleteFileTarget = entry">Delete</KButton>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <!-- Configuration Tab -->
      <section v-else-if="activeTab === 'configuration'" class="a-split">
        <form class="a-form-stack" @submit.prevent="saveConfig">
          <div class="a-grid-2">
            <KSelect v-model="preferredNode" label="Preferred node" :options="nodeOptions" />
            <KSelect v-model="schedulingMode" label="Scheduling mode" :options="schedulingOptions" />
          </div>

          <div class="u-section">
            <h2 class="u-section-title">Environment Variables</h2>
            <KInput
              v-for="(_, key) in envVars"
              :key="key"
              v-model="envVars[key]"
              :label="String(key)"
              mono
            />
          </div>

          <div style="display: flex; justify-content: flex-end;">
            <KButton type="submit" variant="primary" :loading="savingConfig">Save configuration</KButton>
          </div>
        </form>

        <div class="u-section">
          <h2 class="u-section-title">Rendered Kubernetes YAML</h2>
          <div class="u-code">
            <pre><code>{{ renderedYaml }}</code></pre>
          </div>
        </div>
      </section>

      <!-- Network Tab -->
      <section v-else-if="activeTab === 'network'" class="u-section">
        <div class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Port Name</th>
                <th>Container Port</th>
                <th>Protocol</th>
                <th>Exposure</th>
                <th>External Endpoint</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="p in server?.ports || []" :key="p.id">
                <td><span class="u-name">{{ p.name }}</span></td>
                <td class="is-mono">{{ p.port }}</td>
                <td class="is-mono">{{ p.protocol }}</td>
                <td class="is-mono">{{ p.exposure }}</td>
                <td class="is-mono">
                  {{ p.external_ip ? `${p.external_ip}:${p.external_port || p.port}` : 'pending / internal' }}
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>
    </div>

    <KConfirmDialog
      :open="confirmKillOpen"
      :title="`Force kill ${server?.name || 'server'}?`"
      description="Immediately terminates the StatefulSet pod without a graceful save."
      confirm-label="Force kill"
      tone="danger"
      @close="confirmKillOpen = false"
      @confirm="sendPower('kill')"
    />

    <KConfirmDialog
      :open="confirmDeleteOpen"
      :title="`Delete ${server?.name || 'server'}?`"
      description="Deletes the Kubernetes StatefulSet, Services, PVC, and database record permanently."
      confirm-label="Delete permanently"
      tone="danger"
      :loading="deletingServer"
      @close="confirmDeleteOpen = false"
      @confirm="deleteServer"
    />

    <KConfirmDialog
      :open="Boolean(deleteFileTarget)"
      :title="`Delete ${deleteFileTarget?.name || ''}?`"
      description="Removes this file or directory from the server volume."
      confirm-label="Delete"
      tone="danger"
      @close="deleteFileTarget = null"
      @confirm="confirmDeleteFile"
    />
  </div>
</template>
