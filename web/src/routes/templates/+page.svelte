<script lang="ts">
  import { goto } from '$app/navigation';
  import {
    Button,
    Callout,
    Checkbox,
    CodeBlock,
    CodeEditor,
    ConfirmDialog,
    Drawer,
    EmptyState,
    ErrorState,
    FileDrop,
    Icon,
    Input,
    Inspector,
    KeyValue,
    PageHeader,
    PageLayout,
    Section,
    Segmented,
    Skeleton,
    Table,
    errorMessage,
    pushToast,
    type IconName,
    type TableColumn, Reveal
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

  let loaded = $state(false);
  let query = $state('');
  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return q ? templates.filter((t) => [t.name, t.slug, t.category, t.spec.metadata.description].some((x) => x?.toLowerCase().includes(q))) : templates;
  });

  async function loadTemplates(): Promise<void> {
    try {
      templates = await api.get<TemplateRecord[]>('/templates');
      loaded = true;
      error = null;
    } catch (err) {
      error = errorMessage(err);
    }
  }

  $effect(() => {
    void loadTemplates();
  });

  const selected = $derived(
    templates.find((t) => t.id === selectedId) ?? null
  );

  async function createFromYaml(): Promise<void> {
    if (importing) return;
    importing = true;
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
    } finally {
      importing = false;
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
    try {
      const tgt = deleteTarget;
      await api.delete(`/templates/${tgt.id}`);
      deleteTarget = null;
      selectedId = null;
      await loadTemplates();
      pushToast({ title: `Deleted ${tgt.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: `Could not delete ${deleteTarget?.name ?? 'the template'}`, description: errorMessage(err), tone: 'danger' });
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
    { key: 'slug', label: 'ID', mono: true, optional: true },
    { key: 'category', label: 'Category', text: (r) => titled(r.category) },
    { key: 'source', label: 'From', text: (r) => fromText(r.source) },
    {
      key: 'ports',
      label: 'Ports',
      mono: true,
      text: (r) => r.spec.spec.ports.map((p) => `${p.port}/${p.protocol}`).join(', '),
      optional: true
    },
    ...(canCreateServer ? [{ key: 'deploy', label: '', width: 156, render: deployCell }] : [])
  ]);

  const titled = (word: string): string => word.charAt(0).toUpperCase() + word.slice(1);

  /** Where a template comes from. */
  function fromText(source: string): string {
    return source === 'native' ? 'Comes with Halcyon' : /egg|ptero/i.test(source) ? 'Pterodactyl egg' : 'Added here';
  }
</script>

{#snippet deployCell(r: TemplateRow)}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <span class="h-tpl-deploy" onclick={(e) => e.stopPropagation()}>
    <Button size="sm" variant="secondary" icon="plus" onclick={() => void goto(`/servers/new?template=${encodeURIComponent(r.slug)}`)}>Create server</Button>
  </span>
{/snippet}

{#snippet nameCell(r: TemplateRow)}
  <span class="u-name">{r.name}</span>
{/snippet}

{#snippet tplInspector()}
  {#if selected}
    <Inspector title={selected.name} subtitle={fromText(selected.source)} widthKey="halcyon-templates" onclose={() => (selectedId = null)}>
      {#snippet actions()}
        {#if canCreateServer}
          <Button
            size="sm"
            variant="secondary"
            icon="plus"
            onclick={() => void goto(`/servers/new?template=${encodeURIComponent(selected.slug)}`)}
          >
            Create server
          </Button>
        {/if}
        {#if canManageTemplates}
          <Button size="sm" variant="danger" onclick={() => (deleteTarget = selected)}>Delete</Button>
        {/if}
      {/snippet}

      <Section title="What it runs">
        <KeyValue
          items={[
            { label: 'Image', value: selected.spec.spec.image.default, mono: true },
            {
              label: 'Storage',
              value: `${selected.spec.spec.storage.sizeGi} GiB${selected.spec.spec.storage.storageClass ? ` on ${selected.spec.spec.storage.storageClass}` : ''}`
            }
          ]}
        />
      </Section>

      <Section title="Definition">
        <CodeBlock code={selected.yamlSpec} label="YAML" />
      </Section>
    </Inspector>
  {/if}
{/snippet}

<PageLayout variant="split" inspector={selected ? tplInspector : undefined}>
  {#snippet header()}
    <PageHeader
      breadcrumbs={[{ label: 'Game servers' }]}
      title="Templates & eggs"
      description="What a server of each game needs: image, start command, ports and settings."
      loading={!loaded && !error}
      meta={loaded ? [{ value: templates.length, label: templates.length === 1 ? 'template' : 'templates' }] : []}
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

  <Reveal when={error && loaded}>
    <Callout tone="danger" word="No connection">{error}</Callout>
  </Reveal>

  {#if !loaded && error}
    <ErrorState title="The templates could not be loaded" description={error} onretry={() => void loadTemplates()} />
  {:else if !loaded}
    <div class="h-tpl-grid" aria-busy="true">{#each Array(6) as _, i (i)}<Skeleton shape="block" height={145} />{/each}</div>
  {:else if !templates.length}
    <EmptyState title="No templates yet" description="A template tells Halcyon how to run a game. Import a Pterodactyl egg to get the first one.">
      {#snippet action()}{#if canImportEgg}<Button icon="upload" onclick={() => { eggError = null; showEggModal = true; }}>Import Pterodactyl egg</Button>{/if}{/snippet}
    </EmptyState>
  {:else}
  <Input bind:value={query} icon="search" placeholder="Search name, category or description" aria-label="Search templates" class="h-tpl-search" />
  {#if !shown.length}
    <EmptyState title="No template matches" description="Check the spelling, or import an egg for the game.">
      {#snippet action()}<Button onclick={() => (query = '')}>Show all templates</Button>{/snippet}
    </EmptyState>
  {:else if viewMode === 'grid'}
    <div class="h-tpl-grid">
      {#each shown as tpl (tpl.id)}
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
              <span class="h-tpl-meta-line">{titled(tpl.category)}</span>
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
                icon="plus"
                onclick={() => void goto(`/servers/new?template=${encodeURIComponent(tpl.slug)}`)}
              >
                Create server
              </Button>
            {/if}
          </div>
        </article>
      {/each}
    </div>
  {:else}
    <Table
      {columns}
      rows={shown as TemplateRow[]}
      rowKey={(t) => t.id}
      selected={selected?.id ?? null}
      onrowclick={(row) => {
        selectedId = row.id;
      }}
    />
  {/if}
  {/if}
</PageLayout>

<Drawer
  open={showEggModal}
  size="lg"
  title="Import a Pterodactyl egg"
  description="In Pterodactyl or Pelican, open the egg and choose Export. Halcyon turns the file into a template."
  onclose={() => (showEggModal = false)}
>
  <div class="h-drawer-stack">
    <FileDrop
      label="Egg JSON file"
      title="Drop the egg here or"
      hint="A .json file"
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

    <Checkbox bind:checked={eggOverwrite} label="Replace a template with the same ID" />

    <Reveal when={eggError}>
      <Callout tone="danger" word="Import failed">{eggError}</Callout>
    </Reveal>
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
  title="Add a YAML template"
  description="Paste a GameTemplate document (halcyon.io/v1alpha1)."
  onclose={() => (showYamlModal = false)}
>
  <div class="h-drawer-stack">
    <CodeEditor bind:value={yamlInput} label="GameTemplate YAML" language="yaml" height="320px" />
    <Reveal when={yamlError}>
      <Callout tone="danger" word="Invalid YAML">{yamlError}</Callout>
    </Reveal>
  </div>

  {#snippet footer()}
    <Button variant="ghost" onclick={() => (showYamlModal = false)}>Cancel</Button>
    <Button variant="primary" loading={importing} disabled={!yamlInput.trim()} onclick={createFromYaml}>
      Save template
    </Button>
  {/snippet}
</Drawer>

<ConfirmDialog
  open={Boolean(deleteTarget)}
  title={`Delete template ${deleteTarget?.name || ''}?`}
  description="Only works while no server uses it. Servers that exist stay as they are."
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

  :global(.h-tpl-search) { max-width: 420px; }

  .h-drawer-stack {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
</style>
