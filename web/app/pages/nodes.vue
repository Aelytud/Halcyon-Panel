<script setup lang="ts">
import type { ClusterNode, NodesResponse } from '~/composables/useHalcyonApi'

const { apiFetch } = useHalcyonApi()
const nodes = ref<ClusterNode[]>([])
const connected = ref(false)
const infoMessage = ref<string | null>(null)
const selectedName = ref<string | null>(null)

async function loadNodes() {
  try {
    const res = await apiFetch<NodesResponse>('/api/v1/nodes')
    connected.value = res.cluster_connected
    infoMessage.value = res.message || null
    nodes.value = res.nodes
    if (!selectedName.value && res.nodes.length > 0) {
      selectedName.value = res.nodes[0]?.name ?? null
    }
  } catch (err) {
    infoMessage.value = err instanceof Error ? err.message : 'Failed loading nodes'
  }
}

onMounted(loadNodes)

const selected = computed(
  () => nodes.value.find(n => n.name === selectedName.value) ?? nodes.value[0] ?? null
)
</script>

<template>
  <div style="display: flex; flex: 1; min-width: 0; min-height: 0">
    <div class="u-main-col">
      <KPageHeader
        :breadcrumbs="[{ label: 'Cluster' }]"
        title="Cluster nodes"
        description="Kubernetes worker nodes available for preferred or pinned server placement."
        :meta="[
          { value: nodes.length, label: 'nodes' },
          {
            value: connected ? 'connected' : 'offline',
            tone: connected ? 'success' : 'warning'
          }
        ]"
      >
        <template #actions>
          <KButton size="sm" icon="refresh" @click="loadNodes">Refresh</KButton>
        </template>
      </KPageHeader>

      <div class="u-main-body">
        <div v-if="infoMessage" class="u-callout">
          <span class="u-callout-word"><KStatus tone="warning">Cluster</KStatus></span>
          <span class="u-callout-text">{{ infoMessage }}</span>
        </div>

        <div v-if="nodes.length === 0" class="u-empty">
          <p class="u-empty-text">
            <span class="u-empty-title">No Kubernetes nodes visible.</span>
            Run Halcyon inside your cluster or provide a valid kubeconfig to inspect node capacity and select preferred nodes.
          </p>
        </div>

        <div v-else class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Node</th>
                <th>Roles</th>
                <th>CPU</th>
                <th>Memory</th>
                <th>Kubelet</th>
                <th>State</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="node in nodes"
                :key="node.name"
                class="is-clickable"
                :class="{ 'is-selected': selected?.name === node.name }"
                @click="selectedName = node.name"
              >
                <td><span class="u-name is-mono">{{ node.name }}</span></td>
                <td class="is-mono">{{ node.roles.join(', ') || 'worker' }}</td>
                <td class="is-mono">{{ node.cpu_capacity }}</td>
                <td class="is-mono">{{ node.memory_capacity }}</td>
                <td class="is-mono u-muted">{{ node.kubelet_version || '–' }}</td>
                <td>
                  <KStatus :tone="node.ready ? 'success' : 'danger'">
                    {{ node.ready ? 'Ready' : 'NotReady' }}
                  </KStatus>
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
      :subtitle="selected.os_image || 'Kubernetes node'"
    >
      <template #status>
        <KStatus :tone="selected.ready ? 'success' : 'danger'">
          {{ selected.ready ? 'Ready' : 'NotReady' }}
        </KStatus>
      </template>

      <div class="u-section">
        <h2 class="u-section-title">Node Labels</h2>
        <dl class="u-kv">
          <template v-for="(val, key) in selected.labels" :key="key">
            <dt class="is-mono">{{ key }}</dt>
            <dd class="is-mono">{{ val }}</dd>
          </template>
        </dl>
      </div>
    </KInspector>
  </div>
</template>
