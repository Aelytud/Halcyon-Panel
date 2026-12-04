<script lang="ts">
  import {
    Button,
    Callout,
    ConfirmDialog,
    Dialog,
    Icon,
    Inspector,
    PageHeader,
    Table,
    pushToast,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { apiFetch } from '$lib/api/halcyon.js';
  import type { TemplateRecord } from '$lib/types/halcyon.js';

  type TemplateRow = TemplateRecord & Record<string, unknown>;

  let templates = $state<TemplateRecord[]>([]);
  let selectedId = $state<string | null>(null);
  let error = $state<string | null>(null);

  let showYamlModal = $state(false);
  let yamlInput = $state('');

  let showEggModal = $state(false);
  let eggJsonInput = $state('');
  let importing = $state(false);
  let deleteTarget = $state<TemplateRecord | null>(null);
  let deleting = $state(false);

  async function loadTemplates(): Promise<void> {
    error = null;
    try {
      templates = await apiFetch<TemplateRecord[]>('/api/v1/templates');
      if (!selectedId && templates[0]) {
        selectedId = templates[0].id;
      }
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed loading templates';
    }
  }

  $effect(() => {
    void loadTemplates();
  });

  const selected = $derived(
    templates.find((t) => t.id === selectedId) ?? templates[0] ?? null
  );

  async function createFromYaml(): Promise<void> {
    try {
      const rec = await apiFetch<TemplateRecord>('/api/v1/templates', {
        method: 'POST',
        body: JSON.stringify({ yaml: yamlInput })
      });
      showYamlModal = false;
      yamlInput = '';
      await loadTemplates();
      selectedId = rec.id;
      pushToast({ title: `Saved ${rec.name}`, tone: 'success' });
    } catch (err) {
      error = err instanceof Error ? err.message : 'Invalid YAML template';
    }
  }

  async function importEgg(): Promise<void> {
    importing = true;
    error = null;
    try {
      const rec = await apiFetch<TemplateRecord>('/api/v1/templates/import/pterodactyl', {
        method: 'POST',
        body: JSON.stringify({ egg_json: eggJsonInput })
      });
      showEggModal = false;
      eggJsonInput = '';
      await loadTemplates();
      selectedId = rec.id;
      pushToast({ title: `Imported ${rec.name}`, tone: 'success' });
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed importing Pterodactyl egg';
    } finally {
      importing = false;
    }
  }

  async function confirmDeleteTemplate(): Promise<void> {
    if (!deleteTarget) return;
    deleting = true;
    error = null;
    try {
      const tgt = deleteTarget;
      await apiFetch(`/api/v1/templates/${tgt.id}`, { method: 'DELETE' });
      deleteTarget = null;
      selectedId = null;
      await loadTemplates();
      pushToast({ title: `Deleted ${tgt.name}`, tone: 'info' });
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed deleting template';
      deleteTarget = null;
    } finally {
      deleting = false;
    }
  }

  function handleEggFileUpload(ev: Event): void {
    const input = ev.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    void file.text().then((txt) => {
      eggJsonInput = txt;
    });
  }

  const columns: TableColumn<TemplateRow>[] = [
    { key: 'name', label: 'Name', sortable: true, render: nameCell },
    { key: 'slug', label: 'ID', mono: true },
    { key: 'category', label: 'Category' },
    { key: 'runtime', label: 'Runtime', mono: true, text: (r) => r.spec.spec.runtime },
    { key: 'source', label: 'Source', mono: true, muted: true },
    {
      key: 'ports',
      label: 'Ports',
      mono: true,
      text: (r) => r.spec.spec.ports.map((p) => `${p.port}/${p.protocol}`).join(', ')
    }
  ];
</script>

{#snippet nameCell(r: TemplateRow)}
  <span class="u-name">{r.name}</span>
{/snippet}

<div style="display: flex; flex: 1; min-width: 0; min-height: 0">
  <div class="u-main-col">
    <PageHeader
      breadcrumbs={[{ label: 'Workloads' }]}
      title="Templates & eggs"
      description="Declarative Halcyon YAML definitions and converted Pterodactyl eggs."
      meta={[{ value: templates.length, label: 'templates' }]}
    >
      {#snippet actions()}
        <Button size="sm" onclick={() => (showYamlModal = true)}>Add YAML</Button>
        <Button size="sm" variant="primary" onclick={() => (showEggModal = true)}>
          Import Pterodactyl egg
        </Button>
      {/snippet}
    </PageHeader>

    <div class="u-main-body">
      {#if error}
        <Callout tone="danger" word="Error">{error}</Callout>
      {/if}

      <Table
        {columns}
        rows={templates as TemplateRow[]}
        selected={selected?.id ?? null}
        onrowclick={(row) => {
          selectedId = row.id;
        }}
      />
    </div>

    <Dialog
      open={showEggModal}
      title="Import Pterodactyl Egg (.json)"
      description="Upload or paste a Pterodactyl Egg v1/v2 JSON export. Halcyon converts Docker images, install scripts, startup commands, variables, and config files into a native YAML template."
      maxWidth="640px"
      onclose={() => (showEggModal = false)}
    >
      <div style="display: flex; flex-direction: column; gap: 12px">
        <label class="u-drop">
          <input type="file" accept=".json,application/json" onchange={handleEggFileUpload} />
          <Icon name="plus" />
          <span class="u-drop-strong">Drop Pterodactyl egg JSON or browse</span>
          <span class="u-drop-hint">Parsed on the backend into halcyon.io/v1alpha1 YAML</span>
        </label>

        <label class="u-field">
          <span class="u-field-label">Egg JSON</span>
          <textarea
            bind:value={eggJsonInput}
            class="a-editor-area"
            style="min-height: 200px"
            placeholder={'{ "name": "..." }'}
          ></textarea>
        </label>
      </div>

      {#snippet footer()}
        <Button variant="ghost" onclick={() => (showEggModal = false)}>Cancel</Button>
        <Button
          variant="primary"
          loading={importing}
          disabled={!eggJsonInput.trim()}
          onclick={importEgg}
        >
          Import egg
        </Button>
      {/snippet}
    </Dialog>

    <Dialog
      open={showYamlModal}
      title="Add Halcyon YAML Template"
      description="Paste an halcyon.io/v1alpha1 GameTemplate YAML document."
      maxWidth="640px"
      onclose={() => (showYamlModal = false)}
    >
      <textarea bind:value={yamlInput} class="a-editor-area" style="min-height: 260px"></textarea>

      {#snippet footer()}
        <Button variant="ghost" onclick={() => (showYamlModal = false)}>Cancel</Button>
        <Button variant="primary" disabled={!yamlInput.trim()} onclick={createFromYaml}>
          Save template
        </Button>
      {/snippet}
    </Dialog>
  </div>

  {#if selected}
    <Inspector title={selected.name} subtitle={`${selected.slug} · ${selected.source}`}>
      {#snippet actions()}
        <Button size="sm" variant="danger" onclick={() => (deleteTarget = selected)}>Delete</Button>
      {/snippet}

      <div class="u-section">
        <h2 class="u-section-title">Default Image &amp; Storage</h2>
        <dl class="u-kv">
          <dt>Runtime</dt>
          <dd class="is-mono">{selected.spec.spec.runtime}</dd>
          <dt>Image</dt>
          <dd class="is-mono">{selected.spec.spec.image.default}</dd>
          <dt>Storage</dt>
          <dd class="is-mono">
            {selected.spec.spec.storage.sizeGi} GiB · {selected.spec.spec.storage.storageClass}
          </dd>
        </dl>
      </div>

      <div class="u-section">
        <h2 class="u-section-title">YAML Spec</h2>
        <div class="u-code">
          <pre><code>{selected.yaml_spec}</code></pre>
        </div>
      </div>
    </Inspector>
  {/if}

  <ConfirmDialog
    open={Boolean(deleteTarget)}
    title={`Delete template ${deleteTarget?.name || ''}?`}
    description="Fails if existing servers reference this template."
    confirmLabel="Delete"
    tone="danger"
    loading={deleting}
    onclose={() => (deleteTarget = null)}
    onconfirm={confirmDeleteTemplate}
  />
</div>
