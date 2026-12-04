<script setup lang="ts">
import type { AuthentikRoleMapping, Group, Role } from '~/composables/useHalcyonApi'

const { apiFetch } = useHalcyonApi()
const { pushToast } = useToast()

const activeTab = ref('mappings')
const mappings = ref<AuthentikRoleMapping[]>([])
const roles = ref<Role[]>([])
const groups = ref<Group[]>([])
const allPermissions = ref<string[]>([])
const error = ref<string | null>(null)
const removeMappingTarget = ref<AuthentikRoleMapping | null>(null)

const newMapping = reactive({
  authentik_group_name: '',
  role_id: ''
})

const newRole = reactive({
  name: '',
  description: '',
  permissions: [] as string[]
})

const roleOptions = computed(() =>
  roles.value.map(r => ({ value: r.id, label: r.name }))
)

async function loadAll() {
  error.value = null
  const [mRes, rRes, gRes, pRes] = await Promise.allSettled([
    apiFetch<AuthentikRoleMapping[]>('/api/v1/rbac/mappings'),
    apiFetch<Role[]>('/api/v1/rbac/roles'),
    apiFetch<Group[]>('/api/v1/rbac/groups'),
    apiFetch<string[]>('/api/v1/rbac/permissions')
  ])
  if (mRes.status === 'fulfilled') mappings.value = mRes.value
  if (rRes.status === 'fulfilled') {
    roles.value = rRes.value
    if (!newMapping.role_id && rRes.value.length > 0) {
      newMapping.role_id = rRes.value[0]?.id ?? ''
    }
  } else {
    error.value = rRes.reason instanceof Error ? rRes.reason.message : 'Admin RBAC permission required to manage roles'
  }
  if (gRes.status === 'fulfilled') groups.value = gRes.value
  if (pRes.status === 'fulfilled') allPermissions.value = pRes.value
}

onMounted(loadAll)

async function addMapping() {
  if (!newMapping.authentik_group_name.trim() || !newMapping.role_id) return
  try {
    await apiFetch('/api/v1/rbac/mappings', {
      method: 'POST',
      body: JSON.stringify(newMapping)
    })
    newMapping.authentik_group_name = ''
    await loadAll()
    pushToast({ title: 'Group mapping added', tone: 'success' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed creating mapping'
  }
}

async function confirmDeleteMapping() {
  if (!removeMappingTarget.value) return
  try {
    await apiFetch(`/api/v1/rbac/mappings/${removeMappingTarget.value.id}`, { method: 'DELETE' })
    removeMappingTarget.value = null
    await loadAll()
    pushToast({ title: 'Mapping removed', tone: 'info' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed removing mapping'
    removeMappingTarget.value = null
  }
}

async function createRole() {
  if (!newRole.name.trim()) return
  try {
    await apiFetch('/api/v1/rbac/roles', {
      method: 'POST',
      body: JSON.stringify(newRole)
    })
    newRole.name = ''
    newRole.description = ''
    newRole.permissions = []
    await loadAll()
    pushToast({ title: 'Role saved', tone: 'success' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed saving role'
  }
}

function togglePerm(perm: string) {
  const idx = newRole.permissions.indexOf(perm)
  if (idx >= 0) newRole.permissions.splice(idx, 1)
  else newRole.permissions.push(perm)
}
</script>

<template>
  <div class="u-main-col">
    <KPageHeader
      :breadcrumbs="[{ label: 'System' }]"
      title="Access, RBAC & Appearance"
      description="Synchronize Authentik groups to Halcyon roles, inspect permissions, and select your theme."
      :meta="[
        { value: mappings.length, label: 'mappings' },
        { value: roles.length, label: 'roles' },
        { value: groups.length, label: 'groups' }
      ]"
    >
      <template #tabs>
        <KTabs
          v-model="activeTab"
          :items="[
            { value: 'mappings', label: 'Group mappings', count: mappings.length },
            { value: 'roles', label: 'Roles', count: roles.length },
            { value: 'groups', label: 'Synced groups', count: groups.length },
            { value: 'appearance', label: 'Appearance' }
          ]"
        />
      </template>
    </KPageHeader>

    <div class="u-main-body">
      <div v-if="error && activeTab !== 'appearance'" class="u-callout">
        <span class="u-callout-word"><KStatus tone="warning">Notice</KStatus></span>
        <span class="u-callout-text">{{ error }}</span>
      </div>

      <!-- Group mappings -->
      <section v-if="activeTab === 'mappings'" class="u-section">
        <form class="u-toolbar" style="max-width: 680px; align-items: flex-end;" @submit.prevent="addMapping">
          <div style="flex: 1">
            <KInput
              v-model="newMapping.authentik_group_name"
              label="Authentik group"
              placeholder="friends-mc"
              mono
            />
          </div>
          <div style="width: 190px">
            <KSelect
              v-model="newMapping.role_id"
              label="Role"
              :options="roleOptions"
            />
          </div>
          <KButton type="submit" variant="primary" size="sm">Map group</KButton>
        </form>

        <div class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Authentik Group</th>
                <th>Halcyon Role</th>
                <th class="is-num">Action</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="m in mappings" :key="m.id">
                <td class="is-mono">{{ m.authentik_group_name }}</td>
                <td><span class="u-name">{{ m.role_name || m.role_id }}</span></td>
                <td class="is-num">
                  <KButton size="sm" variant="danger" @click="removeMappingTarget = m">
                    Remove
                  </KButton>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <!-- Roles -->
      <section v-else-if="activeTab === 'roles'" class="u-section">
        <form class="a-form-stack" @submit.prevent="createRole">
          <div class="a-grid-2">
            <KInput v-model="newRole.name" label="Role name" placeholder="operator" />
            <KInput v-model="newRole.description" label="Description" placeholder="Optional description" />
          </div>

          <div class="a-perm-grid">
            <label v-for="perm in allPermissions" :key="perm" class="u-check">
              <input type="checkbox" :checked="newRole.permissions.includes(perm)" @change="togglePerm(perm)" />
              <span class="u-check-box">
                <svg class="u-icon" viewBox="0 0 12 12"><path d="M2 6.5 4.8 9 10 3" /></svg>
              </span>
              <span class="u-check-label is-mono" style="font-size: 13px;">{{ perm }}</span>
            </label>
          </div>

          <div>
            <KButton type="submit" variant="primary" size="sm">Save role</KButton>
          </div>
        </form>

        <div class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Role</th>
                <th>Description</th>
                <th>Permissions</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="r in roles" :key="r.id">
                <td><span class="u-name">{{ r.name }}</span></td>
                <td class="u-muted">{{ r.description || '–' }}</td>
                <td class="is-mono" style="white-space: normal;">{{ r.permissions.join(', ') }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <!-- Synced Groups -->
      <section v-else-if="activeTab === 'groups'" class="u-table-wrap">
        <table class="u-table">
          <thead>
            <tr>
              <th>Authentik Group Name</th>
              <th>Display Name</th>
              <th>Last Synced</th>
            </tr>
          </thead>
          <tbody>
            <tr v-if="groups.length === 0">
              <td colspan="3" class="u-table-empty">No Authentik groups synced yet.</td>
            </tr>
            <tr v-for="g in groups" :key="g.id">
              <td class="is-mono">{{ g.authentik_group_name }}</td>
              <td>{{ g.display_name }}</td>
              <td class="is-mono u-muted">{{ g.synced_at }}</td>
            </tr>
          </tbody>
        </table>
      </section>

      <!-- Appearance -->
      <section v-else class="u-section" style="max-width: 640px">
        <h2 class="u-section-title">Kronos Theme</h2>
        <p class="u-page-desc">Six Kronos themes stored locally across all views.</p>
        <KThemePicker />
      </section>
    </div>

    <KConfirmDialog
      :open="Boolean(removeMappingTarget)"
      title="Remove role mapping?"
      :description="`Group ${removeMappingTarget?.authentik_group_name || ''} will lose its mapped Halcyon role.`"
      confirm-label="Remove"
      tone="danger"
      @close="removeMappingTarget = null"
      @confirm="confirmDeleteMapping"
    />
  </div>
</template>
