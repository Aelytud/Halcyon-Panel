<script lang="ts">
  import { goto } from '$app/navigation';
  import {
    Badge,
    Button,
    Callout,
    Checkbox,
    CodeBlock,
    CodeEditor,
    ConfirmDialog,
    Drawer,
    FileDrop,
    Icon,
    Inspector,
    KeyValue,
    PageHeader,
    PageLayout,
    Section,
    Segmented,
    Table,
    errorMessage,
    pushToast,
    type IconName,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { hasPerm } from '$lib/state/session.svelte.js';
  import { formatCores, formatMemory, templateColor, templateIcon, type TemplateRecord } from '$lib/types/halcyon.js';

  type TemplateRow = TemplateRecord & Record<string, unknown>;

  let templates = $state<TemplateRecord[]>([]);
  let selectedId = $state<string | null>(null);
  let viewMode = $state<'grid' | 'table'>('grid');
  let error = $state<string | null>(null);

  let showYamlModal = $state(false);
  let yamlInput = $state('');
  let yamlError = $state<string | null>(null);

  let showEggModal = $state(false);
  let eggJsonInput = $state('');
  let eggOverwrite = $state(false);
  let eggError = $state<string | null>(null);
  let importing = $state(false);
  let deleteTarget = $state<TemplateRecord | null>(null);
  let deleting = $state(false);

  const canManageTemplates = $derived(hasPerm('template.manage'));
  const canImportEgg = $derived(hasPerm('egg.import') || hasPerm('template.manage'));
  const canCreateServer = $derived(hasPerm('server.create'));

  async function loadTemplates(): Promise<void> {
    error = null;
    try {
      templates = await api.get<TemplateRecord[]>('/templates');
      if (!selectedId && templates[0]) {
        selectedId = templates[0].id;
      }
    } catch (err) {
      error = errorMessage(err);
    }
  }

  $effect(() => {
    void loadTemplates();
  });

  const selected = $derived(
    templates.find((t) => t.id === selectedId) ?? templates[0] ?? null
  );

  async function createFromYaml(): Promise<void> {
    yamlError = null;
    try {
      const rec = await api.post<TemplateRecord>('/templates', { yaml: yamlInput });
      showYamlModal = false;
      yamlInput = '';
      await loadTemplates();
      selectedId = rec.id;
      pushToast({ title: `Saved ${rec.name}`, tone: 'success' });
    } catch (err) {
      yamlError = errorMessage(err);
    }
  }

  async function importEgg(): Promise<void> {
    importing = true;
    eggError = null;
    try {
      const rec = await api.post<TemplateRecord>('/templates/import/pterodactyl', {
        eggJson: eggJsonInput,
        overwrite: eggOverwrite
      });
      showEggModal = false;
      eggJsonInput = '';
      eggOverwrite = false;
      await loadTemplates();
      selectedId = rec.id;
      pushToast({ title: `Imported ${rec.name}`, tone: 'success' });
    } catch (err) {
      eggError = errorMessage(err);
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
      await api.delete(`/templates/${tgt.id}`);
      deleteTarget = null;
      selectedId = null;
      await loadTemplates();
      pushToast({ title: `Deleted ${tgt.name}`, tone: 'info' });
    } catch (err) {
      error = errorMessage(err);
      deleteTarget = null;
    } finally {
      deleting = false;
    }
  }

  function handleEggFiles(files: File[]): void {
    const file = files[0];
    if (!file) return;
    void file.text().then((txt) => {
      eggJsonInput = txt;
    });
  }

  const columns = $derived<TableColumn<TemplateRow>[]>([
    { key: 'name', label: 'Name', sortable: true, render: nameCell },
    { key: 'slug', label: 'ID', mono: true },
    { key: 'category', label: 'Category', render: categoryCell },
    { key: 'runtime', label: 'Runtime', mono: true, text: (r) => r.spec.spec.runtime },
    { key: 'source', label: 'Source', mono: true, muted: true },
    {
      key: 'ports',
      label: 'Ports',
      mono: true,
      text: (r) => r.spec.spec.ports.map((p) => `${p.port}/${p.protocol}`).join(', '),
      optional: true
    },
    ...(canCreateServer ? [{ key: 'deploy', label: '', width: 112, render: deployCell }] : [])
  ]);
</script>

{#snippet deployCell(r: TemplateRow)}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <span class="h-tpl-deploy" onclick={(e) => e.stopPropagation()}>
    <Button size="sm" variant="secondary" icon="play" onclick={() => void goto(`/servers/new?template=${encodeURIComponent(r.slug)}`)}>Deploy</Button>
  </span>
{/snippet}

{#snippet nameCell(r: TemplateRow)}
  <span class="u-name">{r.name}</span>
{/snippet}

{#snippet categoryCell(r: TemplateRow)}
  <Badge tone={templateColor(r.slug)}>{r.category}</Badge>
{/snippet}

{#snippet tplInspector()}
  {#if selected}
    <Inspector title={selected.name} subtitle={`${selected.slug} · ${selected.source}`} widthKey="halcyon-templates">
      {#snippet actions()}
        {#if canCreateServer}
          <Button
            size="sm"
            variant="secondary"
            icon="play"
            onclick={() => void goto(`/servers/new?template=${encodeURIComponent(selected.slug)}`)}
          >
            Deploy
          </Button>
        {/if}
        {#if canManageTemplates}
          <Button size="sm" variant="danger" onclick={() => (deleteTarget = selected)}>Delete</Button>
        {/if}
      {/snippet}

      <Section title="Default Image & Storage">
        <KeyValue
          items={[
            { label: 'Runtime', value: selected.spec.spec.runtime, mono: true },
            { label: 'Image', value: selected.spec.spec.image.default, mono: true },
            {
              label: 'Storage',
              value: `${selected.spec.spec.storage.sizeGi} GiB · ${selected.spec.spec.storage.storageClass || 'Cluster default'}`,
              mono: true
            }
          ]}
        />
      </Section>

      <Section title="YAML Spec">
        <CodeBlock code={selected.yamlSpec} label="YAML" />
      </Section>
    </Inspector>
  {/if}
{/snippet}

<PageLayout variant="split" inspector={selected ? tplInspector : undefined}>
  {#snippet header()}
    <PageHeader
      breadcrumbs={[{ label: 'Game Servers' }]}
      title="Templates & eggs"
      description="Declarative Halcyon YAML definitions and converted Pterodactyl eggs."
      meta={[{ value: templates.length, label: 'templates' }]}
    >
      {#snippet actions()}
        <Segmented
          value={viewMode}
          items={[
            { value: 'grid', label: 'Cards' },
            { value: 'table', label: 'Table' }
          ]}
          onchange={(v) => (viewMode = v === 'table' ? 'table' : 'grid')}
        />
        {#if canManageTemplates}
          <Button size="sm" onclick={() => { yamlError = null; showYamlModal = true; }}>Add YAML</Button>
        {/if}
        {#if canImportEgg}
          <Button size="sm" variant="primary" icon="upload" onclick={() => { eggError = null; showEggModal = true; }}>
            Import Pterodactyl egg
          </Button>
        {/if}
      {/snippet}
    </PageHeader>
  {/snippet}

  {#if error}
    <Callout tone="danger" word="Error">{error}</Callout>
  {/if}

  {#if viewMode === 'grid'}
    <div class="h-tpl-grid">
      {#each templates as tpl (tpl.id)}
        {@const c = templateColor(tpl.slug)}
        {@const ic = templateIcon(tpl.slug, tpl.spec.spec.runtime)}
        {@const isSel = selected?.id === tpl.id}
        <article
          class={['h-tpl-card', isSel && 'is-selected'].filter(Boolean).join(' ')}
          style:--tpl-c={`var(--${c})`}
        >
          <button type="button" class="h-tpl-main" onclick={() => (selectedId = tpl.id)}>
            <div class="h-tpl-head">
              <span class="h-tpl-ident">
                <span class="h-tpl-ico" aria-hidden="true">
                  <Icon name={ic as IconName} size={18} />
                </span>
                <span class="h-tpl-title">{tpl.name}</span>
              </span>
              <span class="h-tpl-meta-line u-mono">{tpl.category} · {tpl.spec.spec.runtime}</span>
            </div>
            <div class="h-tpl-desc">{tpl.spec.metadata.description || tpl.spec.spec.image.default}</div>
          </button>
          <div class="h-tpl-foot">
            <span class="u-muted h-tpl-res" title="Default limits: CPU, memory and disk">
              {formatCores(tpl.spec.spec.resources.limits.cpu)} · {formatMemory(tpl.spec.spec.resources.limits.memory).replace('.0 ', ' ')} · {tpl.spec.spec.storage.sizeGi} GiB disk
            </span>
            {#if canCreateServer}
              <Button
                size="sm"
                variant="secondary"
                icon="play"
                onclick={() => void goto(`/servers/new?template=${encodeURIComponent(tpl.slug)}`)}
              >
                Deploy
              </Button>
            {/if}
          </div>
        </article>
      {/each}
    </div>
  {:else}
    <Table
      {columns}
      rows={templates as TemplateRow[]}
      selected={selected?.id ?? null}
      onrowclick={(row) => {
        selectedId = row.id;
      }}
    />
  {/if}
</PageLayout>

<Drawer
  open={showEggModal}
  size="lg"
  title="Import Pterodactyl Egg (.json)"
  description="Upload or paste a Pterodactyl Egg v1/v2 JSON export. Halcyon converts Docker images, install scripts, startup commands, variables, and config files into a native YAML template."
  onclose={() => (showEggModal = false)}
>
  <div class="h-drawer-stack">
    <FileDrop
      label="Egg JSON file"
      title="Drop Pterodactyl egg JSON or"
      hint="Parsed on the backend into halcyon.io/v1alpha1 YAML"
      accept=".json,application/json"
      multiple={false}
      onfiles={handleEggFiles}
    />

    <CodeEditor
      bind:value={eggJsonInput}
      label="Egg JSON"
      language="json"
      height="240px"
    />

    <Checkbox bind:checked={eggOverwrite} label="Overwrite existing template with the same ID" />

    {#if eggError}
      <Callout tone="danger" word="Import failed">{eggError}</Callout>
    {/if}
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
</Drawer>

<Drawer
  open={showYamlModal}
  size="lg"
  title="Add Halcyon YAML Template"
  description="Paste an halcyon.io/v1alpha1 GameTemplate YAML document."
  onclose={() => (showYamlModal = false)}
>
  <div class="h-drawer-stack">
    <CodeEditor bind:value={yamlInput} label="GameTemplate YAML" language="yaml" height="320px" />
    {#if yamlError}
      <Callout tone="danger" word="Invalid YAML">{yamlError}</Callout>
    {/if}
  </div>

  {#snippet footer()}
    <Button variant="ghost" onclick={() => (showYamlModal = false)}>Cancel</Button>
    <Button variant="primary" disabled={!yamlInput.trim()} onclick={createFromYaml}>
      Save template
    </Button>
  {/snippet}
</Drawer>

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

<style>
  .h-tpl-ident {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }

  .h-drawer-stack {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
</style>
