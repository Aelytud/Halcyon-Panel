<script setup lang="ts">
import type { TemplateRecord } from '~/composables/useHalcyonApi'

const { apiFetch } = useHalcyonApi()
const { pushToast } = useToast()

const templates = ref<TemplateRecord[]>([])
const selectedId = ref<string | null>(null)
const error = ref<string | null>(null)

const showYamlModal = ref(false)
const yamlInput = ref('')

const showEggModal = ref(false)
const eggJsonInput = ref('')
const importing = ref(false)
const deleteTarget = ref<TemplateRecord | null>(null)
const deleting = ref(false)

async function loadTemplates() {
  error.value = null
  try {
    templates.value = await apiFetch<TemplateRecord[]>('/api/v1/templates')
    if (!selectedId.value && templates.value.length > 0) {
      selectedId.value = templates.value[0]?.id ?? null
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed loading templates'
  }
}

onMounted(loadTemplates)

const selected = computed(
  () => templates.value.find(t => t.id === selectedId.value) ?? templates.value[0] ?? null
)

async function createFromYaml() {
  try {
    const rec = await apiFetch<TemplateRecord>('/api/v1/templates', {
      method: 'POST',
      body: JSON.stringify({ yaml: yamlInput.value })
    })
    showYamlModal.value = false
    yamlInput.value = ''
    await loadTemplates()
    selectedId.value = rec.id
    pushToast({ title: `Saved ${rec.name}`, tone: 'success' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Invalid YAML template'
  }
}

async function importEgg() {
  importing.value = true
  error.value = null
  try {
    const rec = await apiFetch<TemplateRecord>('/api/v1/templates/import/pterodactyl', {
      method: 'POST',
      body: JSON.stringify({ egg_json: eggJsonInput.value })
    })
    showEggModal.value = false
    eggJsonInput.value = ''
    await loadTemplates()
    selectedId.value = rec.id
    pushToast({ title: `Imported ${rec.name}`, tone: 'success' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed importing Pterodactyl egg'
  } finally {
    importing.value = false
  }
}

async function confirmDeleteTemplate() {
  if (!deleteTarget.value) return
  deleting.value = true
  error.value = null
  try {
    const tgt = deleteTarget.value
    await apiFetch(`/api/v1/templates/${tgt.id}`, { method: 'DELETE' })
    deleteTarget.value = null
    selectedId.value = null
    await loadTemplates()
    pushToast({ title: `Deleted ${tgt.name}`, tone: 'info' })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed deleting template'
    deleteTarget.value = null
  } finally {
    deleting.value = false
  }
}

function handleEggFileUpload(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  file.text().then((txt) => {
    eggJsonInput.value = txt
  })
}
</script>

<template>
  <div style="display: flex; flex: 1; min-width: 0; min-height: 0">
    <div class="u-main-col">
      <KPageHeader
        :breadcrumbs="[{ label: 'Workloads' }]"
        title="Templates & eggs"
        description="Declarative Halcyon YAML definitions and converted Pterodactyl eggs."
        :meta="[{ value: templates.length, label: 'templates' }]"
      >
        <template #actions>
          <KButton size="sm" @click="showYamlModal = true">Add YAML</KButton>
          <KButton size="sm" variant="primary" @click="showEggModal = true">
            Import Pterodactyl egg
          </KButton>
        </template>
      </KPageHeader>

      <div class="u-main-body">
        <div v-if="error" class="u-callout">
          <span class="u-callout-word"><KStatus tone="danger">Error</KStatus></span>
          <span class="u-callout-text">{{ error }}</span>
        </div>

        <div class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Name</th>
                <th>ID</th>
                <th>Category</th>
                <th>Runtime</th>
                <th>Source</th>
                <th>Ports</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="t in templates"
                :key="t.id"
                class="is-clickable"
                :class="{ 'is-selected': selected?.id === t.id }"
                @click="selectedId = t.id"
              >
                <td><span class="u-name">{{ t.name }}</span></td>
                <td class="is-mono">{{ t.slug }}</td>
                <td>{{ t.category }}</td>
                <td class="is-mono">{{ t.spec.spec.runtime }}</td>
                <td class="is-mono u-muted">{{ t.source }}</td>
                <td class="is-mono">{{ t.spec.spec.ports.map(p => `${p.port}/${p.protocol}`).join(', ') }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>

      <KDialog
        :open="showEggModal"
        title="Import Pterodactyl Egg (.json)"
        description="Upload or paste a Pterodactyl Egg v1/v2 JSON export. Halcyon converts Docker images, install scripts, startup commands, variables, and config files into a native YAML template."
        wide
        @close="showEggModal = false"
      >
        <label class="u-drop">
          <input type="file" accept=".json,application/json" @change="handleEggFileUpload" />
          <KIcon name="upload" />
          <span class="u-drop-strong">Drop Pterodactyl egg JSON or browse</span>
          <span class="u-drop-hint">Parsed on the backend into halcyon.io/v1alpha1 YAML</span>
        </label>

        <label class="u-field">
          <span class="u-field-label">Egg JSON</span>
          <textarea v-model="eggJsonInput" class="a-editor-area" style="min-height: 200px;" placeholder="{ &quot;name&quot;: &quot;...&quot; }" />
        </label>

        <template #footer>
          <KButton variant="ghost" @click="showEggModal = false">Cancel</KButton>
          <KButton
            variant="primary"
            :loading="importing"
            :disabled="!eggJsonInput.trim()"
            @click="importEgg"
          >
            Import egg
          </KButton>
        </template>
      </KDialog>

      <KDialog
        :open="showYamlModal"
        title="Add Halcyon YAML Template"
        description="Paste an halcyon.io/v1alpha1 GameTemplate YAML document."
        wide
        @close="showYamlModal = false"
      >
        <textarea v-model="yamlInput" class="a-editor-area" style="min-height: 260px;" />
        <template #footer>
          <KButton variant="ghost" @click="showYamlModal = false">Cancel</KButton>
          <KButton variant="primary" :disabled="!yamlInput.trim()" @click="createFromYaml">
            Save template
          </KButton>
        </template>
      </KDialog>
    </div>

    <KInspector
      v-if="selected"
      :title="selected.name"
      :subtitle="`${selected.slug} · ${selected.source}`"
    >
      <template #actions>
        <KButton size="sm" variant="danger" @click="deleteTarget = selected">Delete</KButton>
      </template>

      <div class="u-section">
        <h2 class="u-section-title">Default Image &amp; Storage</h2>
        <dl class="u-kv">
          <dt>Runtime</dt>
          <dd class="is-mono">{{ selected.spec.spec.runtime }}</dd>
          <dt>Image</dt>
          <dd class="is-mono">{{ selected.spec.spec.image.default }}</dd>
          <dt>Storage</dt>
          <dd class="is-mono">{{ selected.spec.spec.storage.sizeGi }} GiB · {{ selected.spec.spec.storage.storageClass }}</dd>
        </dl>
      </div>

      <div class="u-section">
        <h2 class="u-section-title">YAML Spec</h2>
        <div class="u-code">
          <pre><code>{{ selected.yaml_spec }}</code></pre>
        </div>
      </div>
    </KInspector>

    <KConfirmDialog
      :open="Boolean(deleteTarget)"
      :title="`Delete template ${deleteTarget?.name || ''}?`"
      description="Fails if existing servers reference this template."
      confirm-label="Delete"
      tone="danger"
      :loading="deleting"
      @close="deleteTarget = null"
      @confirm="confirmDeleteTemplate"
    />
  </div>
</template>
