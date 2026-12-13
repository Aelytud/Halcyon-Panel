<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Button,
    Callout,
    Checkbox,
    CopyValue,
    Icon,
    Input,
    KeyValueEditor,
    Select,
    Textarea,
    errorMessage,
    pushToast,
    type KeyValueRow
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { getAccess, session } from '$lib/state/session.svelte.js';
  import { primaryAddress, type ClusterNode, type Group, type NodesResponse, type Server, type TemplateRecord, type UserSummary } from '$lib/types/halcyon.js';

  /*
   * Three places, all in the URL so reload and back work:
   *   /servers/new                 – pick where the server comes from
   *   /servers/new?template=paper  – one page of settings, advanced parts folded away
   *   /servers/new?created=<id>    – the server being set up, step by step
   */
  const templateParam = $derived(page.url.searchParams.get('template'));
  const createdParam = $derived(page.url.searchParams.get('created'));
  const phase = $derived(createdParam ? 'deploy' : templateParam ? 'setup' : 'source');

  let templates = $state<TemplateRecord[]>([]);
  let nodes = $state<ClusterNode[]>([]);
  let groups = $state<Group[]>([]);
  let users = $state<UserSummary[]>([]);
  let existing = $state<string[]>([]);
  let loadError = $state<string | null>(null);
  let loaded = $state(false);

  $effect(() => {
    void Promise.all([
      api.get<TemplateRecord[]>('/templates'),
      api.get<NodesResponse>('/nodes').catch(() => ({ nodes: [] as ClusterNode[] }) as NodesResponse),
      api.get<Group[]>('/rbac/synced-groups').catch(() => [] as Group[]),
      api.get<UserSummary[]>('/rbac/users').catch(() => [] as UserSummary[]),
      api.get<Server[]>('/servers').catch(() => [] as Server[])
    ])
      .then(([t, n, g, u, s]) => {
        existing = s.map((x) => x.slug);
        templates = t;
        nodes = n.nodes;
        groups = g;
        users = u;
      })
      .catch((err) => (loadError = errorMessage(err)))
      .finally(() => (loaded = true));
  });

  // --- 1. Source ----------------------------------------------------------------------------
  let query = $state('');
  let eggOpen = $state(false);
  let eggJson = $state('');
  let eggError = $state<string | null>(null);
  let importing = $state(false);

  const shownTemplates = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return templates.filter((t) => !q || [t.name, t.category, t.spec.metadata.description].some((s) => s.toLowerCase().includes(q)));
  });

  function pick(t: TemplateRecord): void {
    void goto(`/servers/new?template=${encodeURIComponent(t.slug)}`);
  }

  async function readEggFile(ev: Event): Promise<void> {
    const file = (ev.currentTarget as HTMLInputElement).files?.[0];
    if (file) eggJson = await file.text();
  }

  async function importEgg(): Promise<void> {
    importing = true;
    eggError = null;
    try {
      const rec = await api.post<TemplateRecord>('/templates/import/pterodactyl', { eggJson });
      templates = [...templates, rec];
      pushToast({ title: `Imported ${rec.name}`, tone: 'success' });
      pick(rec);
    } catch (err) {
      eggError = errorMessage(err);
    } finally {
      importing = false;
    }
  }

  // --- 2. Setup ------------------------------------------------------------------------------
  const tpl = $derived(templates.find((t) => t.slug === templateParam) ?? null);

  let name = $state('');
  let nameTouched = $state(false);
  let ownerType = $state<'user' | 'group'>('user');
  let ownerUserId = $state('');
  let ownerGroupId = $state('');
  let size = $state<'small' | 'recommended' | 'large' | 'custom'>('recommended');
  let cpu = $state('2000m');
  let memory = $state('4Gi');
  let disk = $state('20');
  let variables = $state<KeyValueRow[]>([]);
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let exposure = $state<'loadbalancer' | 'nodeport' | 'hostport'>('loadbalancer');
  let storageClass = $state('');
  let image = $state('');
  let startNow = $state(true);
  let submitting = $state(false);
  let submitError = $state<string | null>(null);
  let fieldErrors = $state<Record<string, string>>({});

  const NAME_RE = /^[a-z0-9]([a-z0-9-]{0,40}[a-z0-9])?$/;

  function millicores(v: string): number {
    return v.endsWith('m') ? parseInt(v) : Math.round(parseFloat(v) * 1000);
  }
  function gib(v: string): number {
    return parseFloat(v);
  }
  function cpuText(m: number): string {
    return m % 1000 === 0 ? `${m / 1000}` : `${m}m`;
  }

  const base = $derived(
    tpl
      ? { cpu: millicores(tpl.spec.spec.resources.limits.cpu), mem: gib(tpl.spec.spec.resources.limits.memory), disk: tpl.spec.spec.storage.sizeGi || 20 }
      : { cpu: 2000, mem: 4, disk: 20 }
  );
  const presets = $derived({
    small: { cpu: Math.max(500, base.cpu / 2), mem: Math.max(1, base.mem / 2), disk: Math.max(5, base.disk / 2) },
    recommended: base,
    large: { cpu: base.cpu * 2, mem: base.mem * 2, disk: base.disk * 2 }
  });

  function applySize(next: typeof size): void {
    size = next;
    if (next === 'custom') return;
    const p = presets[next];
    cpu = cpuText(p.cpu);
    memory = `${p.mem}Gi`;
    disk = String(p.disk);
  }

  // Fill defaults once the template is known.
  let filledFor = '';
  $effect(() => {
    if (!tpl || filledFor === tpl.slug) return;
    filledFor = tpl.slug;
    // First free "<game>-N", like a new project name in a dashboard.
    const stem = tpl.slug.startsWith('egg-') ? 'server' : tpl.slug;
    let n = 1;
    while (existing.includes(`${stem}-${n}`)) n++;
    if (!nameTouched) name = `${stem}-${n}`;
    storageClass = tpl.spec.spec.storage.storageClass || '';
    image = tpl.spec.spec.image.default || '';
    variables = tpl.spec.spec.variables.map((v) => ({ key: v.key, value: v.default, fixedKey: true, secret: /PASS|TOKEN|SECRET/.test(v.key), description: `${v.label}. ${v.description}` }));
    applySize('recommended');
    const me = getAccess()?.userId;
    ownerUserId = me ?? users[0]?.id ?? '';
    ownerGroupId = groups[0]?.id ?? '';
  });

  const nameProblem = $derived(!name.trim() ? 'Give the server a name.' : NAME_RE.test(name.trim()) ? null : 'Lowercase letters, digits and dashes; start and end with a letter or digit.');
  const port = $derived(tpl?.spec.spec.ports[0]);
  const sizeOptions = $derived([
    { value: 'small', label: `Small · ${cpuText(presets.small.cpu)} CPU, ${presets.small.mem} GiB` },
    { value: 'recommended', label: `Recommended · ${cpuText(base.cpu)} CPU, ${base.mem} GiB` },
    { value: 'large', label: `Large · ${cpuText(presets.large.cpu)} CPU, ${presets.large.mem} GiB` },
    { value: 'custom', label: 'Custom' }
  ]);

  /** The template's default image and the alternatives it allows (e.g. other Java versions). */
  const imageOptions = $derived.by(() => {
    if (!tpl) return [];
    const img = tpl.spec.spec.image;
    return [...new Set([img.default, ...(img.alternatives ?? [])].filter(Boolean))].map((x) => ({ value: x, label: x.split('/').pop() ?? x }));
  });
  const canSelectNode = $derived(session.can('node.select') || session.isAdmin);

  async function create(ev: Event): Promise<void> {
    ev.preventDefault();
    nameTouched = true;
    if (nameProblem || !tpl) return;
    submitting = true;
    submitError = null;
    fieldErrors = {};
    try {
      const created = await api.post<Server>('/servers', {
        name: name.trim(),
        templateSlug: tpl.slug,
        image: image || undefined,
        ownerType,
        ownerUserId: ownerType === 'user' ? ownerUserId || undefined : undefined,
        ownerGroupId: ownerType === 'group' ? ownerGroupId || undefined : undefined,
        preferredNode: canSelectNode ? preferredNode || null : null,
        schedulingMode,
        storageClass: storageClass.trim() || undefined,
        storageSizeGi: Math.max(1, Number(disk) || 20),
        portExposure: exposure,
        envVars: Object.fromEntries(variables.filter((v) => v.key).map((v) => [v.key, v.value])),
        resourceLimits: { cpuRequest: '500m', memoryRequest: '1Gi', cpuLimit: cpu, memoryLimit: memory },
        startImmediately: startNow
      });
      await goto(`/servers/new?created=${encodeURIComponent(created.id)}&start=${startNow ? 1 : 0}`, { replaceState: true });
    } catch (err) {
      submitError = errorMessage(err);
      const errors = (err as { errors?: { field: string; message: string }[] }).errors;
      if (errors) fieldErrors = Object.fromEntries(errors.map((e) => [e.field, e.message]));
    } finally {
      submitting = false;
    }
  }

  // --- 3. Deploy -----------------------------------------------------------------------------
  interface Stage {
    label: string;
    detail?: string;
  }
  let server = $state<Server | null>(null);
  let since = $state(0);
  let now = $state(Date.now());
  const willStart = $derived(page.url.searchParams.get('start') !== '0');

  const stages = $derived<Stage[]>([
    { label: 'Save the server', detail: server ? `${server.k8sNamespace}/${server.slug}` : undefined },
    { label: 'Create the volume', detail: server ? `${server.storageSizeGi} GiB on ${server.storageClass}` : undefined },
    ...(willStart
      ? [
          { label: 'Schedule on a node', detail: server?.activeNode ?? server?.preferredNode ?? undefined },
          { label: 'Pull the image', detail: tplOf(server)?.spec.spec.image.default },
          { label: 'Start the game', detail: server && primaryAddress(server) ? `listening on ${primaryAddress(server)}` : undefined }
        ]
      : [])
  ]);

  function tplOf(s: Server | null): TemplateRecord | undefined {
    return s ? templates.find((t) => t.slug === s.templateSlug) : undefined;
  }

  // Which stage we are on: finished when the server reports running (or stopped when it
  // was not started); in between, stages advance with time so the log reads naturally.
  const done = $derived(server ? (willStart ? server.status === 'running' : true) : false);
  const failed = $derived(server?.status === 'failed');
  const current = $derived.by(() => {
    if (!server) return 0;
    if (done) return stages.length;
    const elapsed = (now - since) / 1000;
    return Math.min(stages.length - 1, 1 + Math.floor(elapsed / 0.9));
  });

  function stamp(i: number): string {
    const s = Math.min((now - since) / 1000, i * 0.9 + 0.4);
    return `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, '0')}`;
  }

  $effect(() => {
    const id = createdParam;
    if (!id) return;
    since = Date.now();
    const poll = () =>
      void api
        .get<Server>(`/servers/${encodeURIComponent(id)}`)
        .then((s) => (server = s))
        .catch(() => {});
    poll();
    const t = setInterval(() => {
      now = Date.now();
      poll();
    }, 500);
    return () => clearInterval(t);
  });
</script>

{#snippet mark(t: TemplateRecord, big = false)}
  <span class="nw-mark" class:is-big={big} aria-hidden="true">{t.name.replace(/[^A-Za-z0-9 ]/g, '').split(/\s+/).map((w) => w[0]).join('').slice(0, 2).toUpperCase()}</span>
{/snippet}

<div class="u-main-col">
  <div class="u-main-body nw">
    {#if phase === 'source'}
      <header class="nw-head">
        <a class="nw-back" href="/"><Icon name="arrow-left" size={14} /> Servers</a>
        <h1>Create a server</h1>
        <p class="u-muted">Start from a game Halcyon knows, or bring an egg from Pterodactyl.</p>
      </header>

      <div class="nw-sources">
        <section class="nw-source" aria-labelledby="nw-games">
          <div class="nw-source-head">
            <div>
              <h2 id="nw-games">Start from a game</h2>
              <p class="u-muted">Ports, image and startup are set up for you.</p>
            </div>
            <div class="nw-find"><Input bind:value={query} icon="search" placeholder="Find a game" /></div>
          </div>
          {#if loadError}
            <Callout tone="danger" word="Error">{loadError}</Callout>
          {:else if loaded && !shownTemplates.length}
            <p class="u-muted nw-none">{templates.length ? `No game matches “${query}”.` : 'No templates yet. Import an egg on the right.'}</p>
          {:else}
            <ul class="nw-list">
              {#each shownTemplates as t (t.id)}
                <li>
                  <button type="button" class="nw-row" onclick={() => pick(t)}>
                    {@render mark(t)}
                    <span class="nw-row-text">
                      <strong>{t.name}</strong>
                      <span class="u-muted">{t.category} · {t.spec.spec.resources.limits.memory.replace('Gi', ' GiB')} · port {t.spec.spec.ports.map((p) => p.port).join(', ')}</span>
                    </span>
                    {#if t.source !== 'builtin'}<span class="nw-tag">{t.source}</span>{/if}
                    <span class="nw-row-go">Set up <Icon name="arrow-right" size={14} /></span>
                  </button>
                </li>
              {/each}
            </ul>
          {/if}
        </section>

        <aside class="nw-source nw-egg" aria-labelledby="nw-egg">
          <h2 id="nw-egg">Import a Pterodactyl egg</h2>
          <p class="u-muted">Export the egg as JSON in Pterodactyl or Pelican, then drop the file here or paste it.</p>
          {#if eggOpen}
            <label class="nw-file">
              <input type="file" accept=".json,application/json" onchange={readEggFile} />
              <Icon name="upload" size={16} />
              <span>Choose egg file</span>
            </label>
            <Textarea bind:value={eggJson} label="Egg JSON" rows={8} placeholder={'{ "name": "Paper", "docker_images": { … } }'} />
            {#if eggError}<p class="nw-err">{eggError}</p>{/if}
            <div class="nw-row-btns">
              <Button variant="ghost" onclick={() => (eggOpen = false)}>Cancel</Button>
              <Button variant="primary" loading={importing} disabled={!eggJson.trim()} onclick={() => void importEgg()}>Import and continue</Button>
            </div>
          {:else}
            <Button onclick={() => (eggOpen = true)}>Import egg</Button>
          {/if}
        </aside>
      </div>
    {:else if phase === 'setup'}
      <header class="nw-head">
        <a class="nw-back" href="/servers/new"><Icon name="arrow-left" size={14} /> Choose another game</a>
        <h1>Set up your server</h1>
      </header>

      {#if !tpl && loaded}
        <Callout tone="danger" word="Missing">There is no template called “{templateParam}”. <a href="/servers/new">Pick a game</a>.</Callout>
      {:else if tpl}
        <form class="nw-form" onsubmit={create} novalidate>
          <div class="nw-picked">
            {@render mark(tpl, true)}
            <div>
              <strong>{tpl.name}</strong>
              <span class="u-muted">{tpl.spec.metadata.description}</span>
            </div>
          </div>

          <section class="nw-sec">
            <Input
              bind:value={name}
              label="Server name"
              mono
              oninput={() => (nameTouched = true)}
              error={(nameTouched && nameProblem) || fieldErrors.name || undefined}
            />
            <p class="nw-preview">
              Your server will be at
              <span class="u-mono">{port ? `<address>:${port.port}` : 'an internal address'}</span>
              and run as <span class="u-mono">halcyon-games/{name.trim() || '…'}</span>.
            </p>
            <div class="nw-2">
              <Select value={ownerType} label="Owner" options={[{ value: 'user', label: 'A person' }, { value: 'group', label: 'A group' }]} onchange={(v) => (ownerType = v === 'group' ? 'group' : 'user')} />
              {#if ownerType === 'user'}
                <Select bind:value={ownerUserId} label="Person" options={users.map((u) => ({ value: u.id, label: u.displayName ?? u.username }))} />
              {:else}
                <Select bind:value={ownerGroupId} label="Group" options={groups.map((g) => ({ value: g.id, label: g.displayName }))} />
              {/if}
            </div>
          </section>

          <section class="nw-sec">
            <h2>Size</h2>
            <Select value={size} label="Preset" options={sizeOptions} onchange={(v) => applySize(v as typeof size)} />
            <div class="nw-3">
              <Input bind:value={cpu} label="CPU" hint="1000m is one core" mono oninput={() => (size = 'custom')} />
              <Input bind:value={memory} label="Memory" mono oninput={() => (size = 'custom')} />
              <Input bind:value={disk} label="Disk (GiB)" type="number" mono oninput={() => (size = 'custom')} />
            </div>
          </section>

          {#if variables.length}
            <details class="nw-more">
              <summary><Icon name="chevron-right" size={14} /> Game settings <span class="u-muted">(advanced) · {variables.length} variables</span></summary>
              <div class="nw-more-body">
                <KeyValueEditor bind:rows={variables} keyLabel="Variable" valueLabel="Value" />
              </div>
            </details>
          {/if}

          <details class="nw-more">
            <summary><Icon name="chevron-right" size={14} /> Placement and network <span class="u-muted">(advanced)</span></summary>
            <div class="nw-more-body nw-2">
              {#if imageOptions.length > 1}
                <Select bind:value={image} label="Image" options={imageOptions} />
              {/if}
              <Select bind:value={preferredNode} label="Node" disabled={!canSelectNode} options={[{ value: '', label: 'Any node' }, ...nodes.map((n) => ({ value: n.name, label: `${n.name}${n.ready ? '' : ' (not ready)'}` }))]} />
              <Select value={schedulingMode} label="Rule" options={[{ value: 'preferred', label: 'Prefer this node' }, { value: 'pinned', label: 'Only this node' }]} onchange={(v) => (schedulingMode = v === 'pinned' ? 'pinned' : 'preferred')} />
              <Select value={exposure} label="Reachable via" options={[{ value: 'loadbalancer', label: 'Load balancer IP' }, { value: 'nodeport', label: 'Node port' }, { value: 'hostport', label: 'Host port' }]} onchange={(v) => (exposure = v as typeof exposure)} />
              <Input bind:value={storageClass} label="Storage class" placeholder="Cluster default" mono />
            </div>
          </details>

          {#if submitError}<Callout tone="danger" word="Not created">{submitError}</Callout>{/if}

          <div class="nw-submit">
            <Checkbox bind:checked={startNow} label="Start it right away" />
            <Button type="submit" variant="primary" loading={submitting}>{startNow ? 'Create and start' : 'Create'}</Button>
          </div>
        </form>
      {/if}
    {:else}
      <header class="nw-head">
        <h1>{done ? (willStart ? `${server?.name} is running` : `${server?.name} is created`) : failed ? `${server?.name} did not start` : `Setting up ${server?.name ?? '…'}`}</h1>
        <p class="u-muted">{done ? 'You can leave this page; the server keeps running.' : 'This takes a few seconds. You can leave the page, setup carries on.'}</p>
      </header>

      <section class="nw-deploy" aria-live="polite">
        <ol class="nw-steps">
          {#each stages as st, i (st.label)}
            {@const state = failed && i === current ? 'fail' : i < current ? 'done' : i === current && !done ? 'run' : 'wait'}
            <li class="nw-step is-{state}">
              <span class="nw-step-glyph" aria-hidden="true">
                {#if state === 'done'}<Icon name="check" size={12} />{:else if state === 'fail'}<Icon name="x" size={12} />{:else if state === 'run'}<span class="nw-spin"></span>{/if}
              </span>
              <span class="nw-step-label">{st.label}</span>
              {#if st.detail && state !== 'wait'}<span class="nw-step-detail u-mono">{st.detail}</span>{/if}
              <span class="nw-step-time u-mono">{state === 'done' || state === 'run' ? stamp(i) : ''}</span>
            </li>
          {/each}
        </ol>

        {#if failed}
          <Callout tone="danger" word="Failed">{server?.clusterWarning ?? 'The server failed to start.'} Open it to read the console.</Callout>
        {/if}

        {#if server && (done || failed)}
          <div class="nw-result">
            {#if primaryAddress(server)}
              <div><span class="u-muted">Address</span> <CopyValue value={primaryAddress(server) ?? ''} /></div>
            {/if}
            <div class="nw-row-btns">
              <Button href="/">Back to servers</Button>
              <Button variant="primary" href={`/servers/${server.id}`}>Open console</Button>
            </div>
          </div>
        {/if}
      </section>
    {/if}
  </div>
</div>

<style>
  .nw { max-width: 1040px; width: 100%; margin: 0 auto; padding: var(--space-8) var(--space-6) var(--space-12); display: flex; flex-direction: column; gap: var(--space-6); }
  .nw-head h1 { margin: var(--space-2) 0 var(--space-1); font-size: 24px; font-weight: 600; letter-spacing: -0.02em; }
  .nw-head p { margin: 0; }
  .nw-back { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; color: var(--ink-muted); text-decoration: none; }
  .nw-back:hover { color: var(--ink); }

  .nw-sources { display: grid; grid-template-columns: minmax(0, 1fr) 320px; gap: var(--space-6); align-items: start; }
  .nw-source { display: flex; flex-direction: column; gap: var(--space-3); }
  .nw-source h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .nw-source p { margin: 2px 0 0; font-size: 13px; }
  .nw-source-head { display: flex; align-items: flex-end; justify-content: space-between; gap: var(--space-4); }
  .nw-find { width: 220px; }
  .nw-none { font-size: 13px; }
  .nw-list { list-style: none; margin: 0; padding: 0; border: 1px solid var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); overflow: hidden; }
  .nw-list li + li { border-top: 1px solid var(--line); }
  .nw-row { display: flex; align-items: center; gap: var(--space-3); width: 100%; padding: 12px 16px; border: 0; background: none; color: var(--ink); font: inherit; text-align: left; cursor: pointer; transition: background-color 120ms ease; }
  .nw-row:hover { background: var(--bg-000); }
  .nw-row:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .nw-row-text { display: flex; flex-direction: column; gap: 1px; flex: 1; min-width: 0; }
  .nw-row-text strong { font-weight: 500; }
  .nw-row-text span { font-size: 12px; }
  .nw-row-go { display: inline-flex; align-items: center; gap: 4px; font-size: 13px; color: var(--ink-muted); }
  .nw-row:hover .nw-row-go { color: var(--ink); }
  .nw-tag { padding: 1px 6px; border: 1px solid var(--line-strong); border-radius: var(--radius-sm); font-size: 11px; color: var(--ink-muted); }
  .nw-mark { display: grid; place-items: center; width: 32px; height: 32px; flex: none; border-radius: 8px; background: var(--bg-000); box-shadow: inset 0 0 0 1px var(--line-strong); font-size: 12px; font-weight: 600; color: var(--ink-muted); }
  .nw-mark.is-big { width: 40px; height: 40px; border-radius: 10px; font-size: 14px; }
  .nw-egg { padding: var(--space-4); border: 1px dashed var(--line-strong); border-radius: var(--radius-md); }
  .nw-egg :global(.u-btn) { align-self: flex-start; }
  .nw-file { position: relative; display: inline-flex; align-items: center; gap: 8px; align-self: flex-start; height: 32px; padding: 0 12px; border-radius: var(--radius-md); box-shadow: inset 0 0 0 1px var(--control-border); font-size: 13px; cursor: pointer; }
  .nw-file input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .nw-file:focus-within { outline: 2px solid var(--focus); outline-offset: 2px; }
  .nw-err { margin: 0; color: var(--danger); font-size: 13px; }
  .nw-row-btns { display: flex; gap: var(--space-2); justify-content: flex-end; }

  .nw-form { display: flex; flex-direction: column; gap: var(--space-6); max-width: 680px; }
  .nw-picked { display: flex; align-items: center; gap: var(--space-3); padding: var(--space-3) var(--space-4); border: 1px solid var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); }
  .nw-picked div { display: flex; flex-direction: column; min-width: 0; }
  .nw-picked span { font-size: 13px; }
  .nw-sec { display: flex; flex-direction: column; gap: var(--space-3); }
  .nw-sec h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .nw-preview { margin: -4px 0 0; font-size: 13px; color: var(--ink-muted); }
  .nw-preview .u-mono { color: var(--ink); font-size: 12px; }
  .nw-2 { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-3); }
  .nw-3 { display: grid; grid-template-columns: repeat(3, 1fr); gap: var(--space-3); }
  .nw-more { border-top: 1px solid var(--line); padding-top: var(--space-3); }
  .nw-more summary { display: flex; align-items: center; gap: 8px; width: fit-content; font-size: 14px; font-weight: 500; cursor: pointer; list-style: none; border-radius: var(--radius-sm); }
  .nw-more summary::-webkit-details-marker { display: none; }
  .nw-more summary:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .nw-more summary :global(.u-icon) { transition: transform 150ms ease; color: var(--ink-muted); }
  .nw-more[open] summary :global(.u-icon) { transform: rotate(90deg); }
  .nw-more summary span { font-weight: 400; font-size: 13px; }
  .nw-more-body { padding-top: var(--space-4); }
  .nw-submit { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); padding-top: var(--space-4); border-top: 1px solid var(--line); }

  .nw-deploy { display: flex; flex-direction: column; gap: var(--space-4); max-width: 720px; }
  .nw-steps { list-style: none; margin: 0; padding: var(--space-2) 0; border: 1px solid var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); }
  .nw-step { display: grid; grid-template-columns: 20px auto 1fr auto; align-items: center; gap: var(--space-3); padding: 10px 16px; font-size: 14px; }
  .nw-step.is-wait { color: var(--ink-subtle); }
  .nw-step-glyph { display: grid; place-items: center; width: 18px; height: 18px; border-radius: 50%; box-shadow: inset 0 0 0 1px var(--line-strong); }
  .nw-step.is-done .nw-step-glyph { background: var(--ink); box-shadow: none; color: var(--bg-100); }
  .nw-step.is-fail .nw-step-glyph { background: var(--danger); box-shadow: none; color: var(--bg-100); }
  .nw-step-detail { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; color: var(--ink-muted); }
  .nw-step-time { font-size: 12px; color: var(--ink-muted); }
  .nw-spin { width: 12px; height: 12px; border: 1.5px solid var(--line-strong); border-top-color: var(--ink); border-radius: 50%; animation: nw-spin 700ms linear infinite; }
  @keyframes nw-spin { to { transform: rotate(360deg); } }
  @media (prefers-reduced-motion: reduce) { .nw-spin { animation-duration: 2s; } }
  .nw-result { display: flex; align-items: center; justify-content: space-between; gap: var(--space-4); flex-wrap: wrap; }
  .nw-result > div:first-child { display: flex; align-items: center; gap: var(--space-2); font-size: 13px; }

  @media (max-width: 860px) {
    .nw-sources { grid-template-columns: 1fr; }
    .nw-2, .nw-3 { grid-template-columns: 1fr; }
  }
</style>
