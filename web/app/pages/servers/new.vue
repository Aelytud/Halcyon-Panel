<script setup lang="ts">
import type {
  AuthMe,
  ClusterNode,
  Group,
  NodesResponse,
  Server,
  TemplateRecord,
  UserSummary
} from '~/composables/useHalcyonApi'

const { apiFetch } = useHalcyonApi()
const { pushToast } = useToast()
const me = useState<AuthMe | null>('halcyon-me')

const templates = ref<TemplateRecord[]>([])
const nodes = ref<ClusterNode[]>([])
const groups = ref<Group[]>([])
const users = ref<UserSummary[]>([])
const error = ref<string | null>(null)
const submitting = ref(false)

const form = reactive({
  name: '',
  template_slug: '',
  owner_type: 'user' as 'user' | 'group',
  owner_user_id: '',
  owner_group_id: '',
  preferred_node: '',
  scheduling_mode: 'preferred' as 'preferred' | 'pinned',
  storage_class: 'longhorn-game-fast',
  storage_size_gi: '20',
  port_exposure: 'loadbalancer' as 'loadbalancer' | 'nodeport' | 'hostport',
  cpu_request: '1000m',
  memory_request: '2Gi',
  cpu_limit: '4000m',
  memory_limit: '6Gi',
  start_immediately: true
})

const envVars = ref<Record<string, string>>({})

const selectedTemplate = computed(
  () => templates.value.find(t => t.slug === form.template_slug) ?? null
)

const templateOptions = computed(() =>
  templates.value.map(t => ({
    value: t.slug,
    label: `${t.name} (${t.spec.spec.runtime})`
  }))
)

const ownerTypeOptions = [
  { value: 'user', label: 'User' },
  { value: 'group', label: 'Authentik Group' }
]

const userOptions = computed(() =>
  users.value.map(u => ({
    value: u.id,
    label: `${u.username}${u.email ? ` (${u.email})` : ''}`
  }))
)

const groupOptions = computed(() =>
  groups.value.map(g => ({
    value: g.id,
    label: g.authentik_group_name
  }))
)

const nodeOptions = computed(() => [
  { value: '', label: 'Auto (cluster scheduler)' },
  ...nodes.value.map(n => ({ value: n.name, label: `${n.name} (${n.cpu_capacity} CPU)` }))
])

const schedulingOptions = [
  { value: 'preferred', label: 'Preferred (soft affinity)' },
  { value: 'pinned', label: 'Pinned (required node)' }
]

const exposureOptions = [
  { value: 'loadbalancer', label: 'LoadBalancer (MetalLB / Cilium)' },
  { value: 'nodeport', label: 'NodePort' },
  { value: 'hostport', label: 'HostPort' }
]

function applyTemplateDefaults(tpl: TemplateRecord) {
  form.storage_class = tpl.spec.spec.storage.storageClass || 'longhorn-game-fast'
  form.storage_size_gi = String(tpl.spec.spec.storage.sizeGi || 20)
  form.cpu_request = tpl.spec.spec.resources.requests.cpu
  form.memory_request = tpl.spec.spec.resources.requests.memory
  form.cpu_limit = tpl.spec.spec.resources.limits.cpu
  form.memory_limit = tpl.spec.spec.resources.limits.memory

  const vars: Record<string, string> = {}
  for (const v of tpl.spec.spec.variables) {
    vars[v.key] = v.default
  }
  envVars.value = vars
}

watch(
  () => form.template_slug,
  () => {
    if (selectedTemplate.value) applyTemplateDefaults(selectedTemplate.value)
  }
)

onMounted(async () => {
  try {
    const [tplList, nodeRes, grpList, userList] = await Promise.all([
      apiFetch<TemplateRecord[]>('/api/v1/templates'),
      apiFetch<NodesResponse>('/api/v1/nodes'),
      apiFetch<Group[]>('/api/v1/rbac/groups'),
      apiFetch<UserSummary[]>('/api/v1/rbac/users')
    ])
    templates.value = tplList
    nodes.value = nodeRes.nodes
    groups.value = grpList
    users.value = userList

    const firstTpl = tplList[0]
    if (firstTpl) {
      form.template_slug = firstTpl.slug
      applyTemplateDefaults(firstTpl)
    }
    if (me.value) {
      form.owner_user_id = me.value.user_id
    } else if (userList[0]) {
      form.owner_user_id = userList[0].id
    }
    if (grpList[0]) {
      form.owner_group_id = grpList[0].id
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed loading creation metadata'
  }
})

async function submit() {
  if (!form.name.trim()) {
    error.value = 'Server name is required.'
    return
  }
  submitting.value = true
  error.value = null
  try {
    const payload = {
      name: form.name.trim(),
      template_slug: form.template_slug,
      owner_type: form.owner_type,
      owner_user_id: form.owner_type === 'user' ? form.owner_user_id || undefined : undefined,
      owner_group_id: form.owner_type === 'group' ? form.owner_group_id || undefined : undefined,
      preferred_node: form.preferred_node || null,
      scheduling_mode: form.scheduling_mode,
      storage_class: form.storage_class,
      storage_size_gi: Math.max(1, Number(form.storage_size_gi) || 20),
      port_exposure: form.port_exposure,
      env_vars: envVars.value,
      resource_limits: {
        cpu_request: form.cpu_request,
        memory_request: form.memory_request,
        cpu_limit: form.cpu_limit,
        memory_limit: form.memory_limit
      },
      start_immediately: form.start_immediately
    }
    const created = await apiFetch<Server>('/api/v1/servers', {
      method: 'POST',
      body: JSON.stringify(payload)
    })
    pushToast({ title: `Created ${created.name}`, tone: 'success' })
    await navigateTo(`/servers/${created.id}`)
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to create server'
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <div class="u-main-col">
    <KPageHeader
      title="New server"
      description="Deploy a game server or virtual machine from an Halcyon YAML template or imported Pterodactyl egg."
      :breadcrumbs="[{ label: 'Servers', to: '/' }, { label: 'New server' }]"
    />

    <div class="u-main-body">
      <div v-if="error" class="u-callout">
        <span class="u-callout-word"><KStatus tone="danger">Error</KStatus></span>
        <span class="u-callout-text">{{ error }}</span>
      </div>

      <div class="a-split">
        <form class="a-form-stack" @submit.prevent="submit">
          <div class="a-grid-2">
            <KInput v-model="form.name" label="Name" placeholder="mc-survival" />
            <KSelect v-model="form.template_slug" label="Template" :options="templateOptions" />
          </div>

          <div class="u-section">
            <h2 class="u-section-title">Ownership</h2>
            <div class="a-grid-2">
              <KSelect v-model="form.owner_type" label="Assign to" :options="ownerTypeOptions" />
              <KSelect
                v-if="form.owner_type === 'user'"
                v-model="form.owner_user_id"
                label="User"
                :options="userOptions"
              />
              <KSelect
                v-else
                v-model="form.owner_group_id"
                label="Authentik Group"
                :options="groupOptions"
              />
            </div>
          </div>

          <div class="u-section">
            <h2 class="u-section-title">Kubernetes Placement</h2>
            <div class="a-grid-2">
              <KSelect v-model="form.preferred_node" label="Preferred node" :options="nodeOptions" />
              <KSelect v-model="form.scheduling_mode" label="Scheduling mode" :options="schedulingOptions" />
            </div>
          </div>

          <div class="u-section">
            <h2 class="u-section-title">Storage &amp; Network</h2>
            <div class="a-grid-2">
              <KInput v-model="form.storage_class" label="StorageClass" mono />
              <KInput v-model="form.storage_size_gi" label="Volume size (GiB)" type="number" mono />
            </div>

            <div class="a-grid-2">
              <KSelect v-model="form.port_exposure" label="Port exposure" :options="exposureOptions" />
              <div class="a-grid-2">
                <KInput v-model="form.cpu_limit" label="CPU limit" placeholder="4000m" mono />
                <KInput v-model="form.memory_limit" label="Memory limit" placeholder="6Gi" mono />
              </div>
            </div>
          </div>

          <div v-if="selectedTemplate && selectedTemplate.spec.spec.variables.length" class="u-section">
            <h2 class="u-section-title">Template Variables</h2>
            <div v-for="v in selectedTemplate.spec.spec.variables" :key="v.key" style="display: flex; flex-direction: column; gap: 4px">
              <KInput
                v-model="envVars[v.key]"
                :label="`${v.label} (${v.key})`"
                :hint="v.description || undefined"
                mono
              />
            </div>
          </div>

          <label class="u-check">
            <input v-model="form.start_immediately" type="checkbox" />
            <span class="u-check-box">
              <svg class="u-icon" viewBox="0 0 12 12"><path d="M2 6.5 4.8 9 10 3" /></svg>
            </span>
            <span class="u-check-text">
              <span class="u-check-label">Start immediately after provisioning</span>
              <span class="u-check-desc">Creates PVC, Services, and StatefulSet with replicas set to 1.</span>
            </span>
          </label>

          <div style="display: flex; gap: 8px; justify-content: flex-end;">
            <KButton variant="ghost" @click="navigateTo('/')">Cancel</KButton>
            <KButton type="submit" variant="primary" :loading="submitting">Create server</KButton>
          </div>
        </form>

        <aside style="display: flex; flex-direction: column; gap: 20px;">
          <div class="u-section">
            <h2 class="u-section-title">Summary</h2>
            <dl class="u-kv">
              <dt>Template</dt>
              <dd class="is-mono">{{ selectedTemplate?.slug || '–' }}</dd>
              <dt>Runtime</dt>
              <dd class="is-mono">{{ selectedTemplate?.spec.spec.runtime || '–' }}</dd>
              <dt>Owner</dt>
              <dd>{{ form.owner_type }}</dd>
              <dt>Node</dt>
              <dd class="is-mono">{{ form.preferred_node || 'auto' }} ({{ form.scheduling_mode }})</dd>
              <dt>Storage</dt>
              <dd class="is-mono">{{ form.storage_size_gi }} GiB · {{ form.storage_class }}</dd>
              <dt>Exposure</dt>
              <dd class="is-mono">{{ form.port_exposure }}</dd>
            </dl>
          </div>

          <div v-if="selectedTemplate" class="u-section">
            <h2 class="u-section-title">Template Ports</h2>
            <dl class="u-kv">
              <template v-for="p in selectedTemplate.spec.spec.ports" :key="p.name + p.protocol">
                <dt>{{ p.name }}</dt>
                <dd class="is-mono">{{ p.port }}/{{ p.protocol }} ({{ p.exposure }})</dd>
              </template>
            </dl>
          </div>
        </aside>
      </div>
    </div>
  </div>
</template>
