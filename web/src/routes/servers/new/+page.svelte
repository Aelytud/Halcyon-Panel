<script lang="ts">
  import { goto } from '$app/navigation';
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { page } from '$app/state';
  import {
    Button,
    Callout,
    Checkbox,
    CopyValue,
    ListSkeleton,
    Icon,
    Input,
    KeyValue,
    KeyValueEditor,
    Segmented,
    Select,
    Steps,
    Switch,
    Textarea,
    errorMessage,
    pushToast,
    type KeyValueRow,
    AsciiLayer
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import DnsNameField from '$lib/components/DnsNameField.svelte';
  import GameArt from '$lib/components/GameArt.svelte';
  import { gameOf } from '$lib/games.js';
  import { getAccess, hasPerm, isAdmin } from '$lib/state/session.svelte.js';
  import {
    formatMi,
    parseCpuMillicores,
    parseMemoryBytes,
    primaryAddress,
    type ClusterNode,
    type DnsInfo,
    type Group,
    type LoadBalancer,
    type MyQuotasResponse,
    type NodesResponse,
    type Server,
    type TemplateRecord,
    type UserSummary
  } from '$lib/types/halcyon.js';

  /*
   * Three places, all in the URL so reload and back work:
   *   /servers/new                 – pick where the server comes from
   *   /servers/new?template=paper  – one page of settings, advanced parts folded away
   *   /servers/new?created=<id>    – the server being set up, step by step
   */
  const templateParam = $derived(page.url.searchParams.get('template'));
  const createdParam = $derived(page.url.searchParams.get('created'));
  const phase = $derived(createdParam ? 'deploy' : templateParam ? 'setup' : 'source');
  const STEPS = [{ label: 'Choose a game' }, { label: 'Set up' }, { label: 'Start' }];
  const stepIndex = $derived(phase === 'deploy' ? 2 : phase === 'setup' ? 1 : 0);

  let templates = $state<TemplateRecord[]>([]);
  let nodes = $state<ClusterNode[]>([]);
  let groups = $state<Group[]>([]);
  let users = $state<UserSummary[]>([]);
  let existing = $state<Set<string>>(new Set());
  let loadError = $state<string | null>(null);
  let loaded = $state(false);
  let dnsInfo = $state<DnsInfo | null>(null);
  let loadBalancers = $state<LoadBalancer[]>([]);
  let myQuotas = $state<MyQuotasResponse | null>(null);

  $effect(() => {
    void api.get<DnsInfo>('/dns').then((d) => (dnsInfo = d.enabled ? d : null)).catch(() => (dnsInfo = null));
    void api.get<LoadBalancer[]>('/load-balancers').then((lbs) => (loadBalancers = lbs)).catch(() => (loadBalancers = []));
    void api.get<MyQuotasResponse>('/quotas/me').then((q) => (myQuotas = q)).catch(() => (myQuotas = null));
    void Promise.all([
      api.get<TemplateRecord[]>('/templates'),
      api.get<NodesResponse>('/nodes').catch(() => ({ nodes: [] as ClusterNode[] }) as NodesResponse),
      api.get<Group[]>('/rbac/synced-groups').catch(() => [] as Group[]),
      api.get<UserSummary[]>('/rbac/users').catch(() => [] as UserSummary[]),
      api.get<Server[]>('/servers').catch(() => [] as Server[])
    ])
      .then(([t, n, g, u, s]) => {
        existing = new Set(
          s.flatMap((x) => [x.name.trim().toLowerCase(), x.slug.replace(/-[0-9a-f]{8}$/, '')])
        );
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
  let sourceTab = $state<'game' | 'egg'>('game');
  let eggJson = $state('');
  let eggOverwrite = $state(false);
  let eggError = $state<string | null>(null);
  let importing = $state(false);
  const canImportEgg = $derived(hasPerm('egg.import') || hasPerm('template.manage'));

  const shownTemplates = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return templates.filter(
      (t) =>
        // Halcyon runs game servers in pods; VM templates from old builds are not offered.
        (t.spec.spec.runtime ?? 'k8s-pod') === 'k8s-pod' &&
        (!q || [t.name, t.category, t.spec.metadata.description].some((s) => s.toLowerCase().includes(q)))
    );
  });

  /** Editions of one game share a tile (20 Minecraft server jars would otherwise flood the grid). */
  const MINECRAFT = /minecraft|paper|purpur|fabric|forge|spigot|bukkit|velocity|bungee|waterfall|folia|quilt/i;
  const familyOf = (t: TemplateRecord) => (MINECRAFT.test(t.slug) || MINECRAFT.test(t.name) ? 'minecraft' : t.slug);
  const FAMILY_NAMES: Record<string, string> = { minecraft: 'Minecraft' };
  /** "Minecraft (Paper)" -> "Paper", "Minecraft: Java Edition" -> "Java Edition". */
  const editionName = (t: TemplateRecord) => t.name.replace(/^minecraft\s*[:(-]?\s*/i, '').replace(/\)$/, '').trim() || t.name;

  const families = $derived.by(() => {
    const map = new Map<string, TemplateRecord[]>();
    for (const t of shownTemplates) {
      const key = familyOf(t);
      map.set(key, [...(map.get(key) ?? []), t]);
    }
    return [...map].map(([key, items]) => ({ key, items, name: items.length > 1 ? (FAMILY_NAMES[key] ?? items[0]!.name) : items[0]!.name }));
  });

  let chosen = $state<string | null>(null);
  const chosenTpl = $derived(templates.find((t) => t.slug === chosen) ?? null);
  const chosenFamily = $derived(chosenTpl ? families.find((f) => f.key === familyOf(chosenTpl)) ?? null : null);

  function chooseFamily(f: { items: TemplateRecord[] }): void {
    if (!f.items.some((t) => t.slug === chosen)) chosen = f.items[0]!.slug;
  }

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
      const rec = await api.post<TemplateRecord>('/templates/import/pterodactyl', {
        eggJson,
        overwrite: eggOverwrite
      });
      templates = [...templates.filter((t) => t.id !== rec.id), rec];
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
  let ownerTouched = $state(false);
  let size = $state<'small' | 'recommended' | 'large' | 'custom'>('recommended');
  /** Shown in plain units (cores, GiB); turned into Kubernetes quantities on submit. */
  let cpu = $state('2');
  let memory = $state('4');
  let disk = $state('20');
  let variables = $state<KeyValueRow[]>([]);
  let lockedVariables = $state<{ label: string; value: string; mono: boolean }[]>([]);
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let exposure = $state<'loadbalancer' | 'nodeport' | 'hostport'>('loadbalancer');
  let storageClass = $state('');
  let image = $state('');
  let startNow = $state(true);
  let dnsDomainId = $state('');
  let dnsName = $state('');
  let dnsPublic = $state(true);
  let dnsValid = $state(true);
  let loadBalancerId = $state('');
  let quotaExempt = $state(false);
  let dnsTouched = false;
  let submitting = $state(false);
  let submitError = $state<string | null>(null);
  let fieldErrors = $state<Record<string, string>>({});

  const NAME_RE = /^[a-z0-9]([a-z0-9-]{0,40}[a-z0-9])?$/;

  function cpuText(m: number): string {
    return String(Math.round(m / 100) / 10);
  }
  function memGiB(qty: string): number {
    const bytes = parseMemoryBytes(qty);
    if (!bytes) return 4;
    return Math.round((bytes / 1024 ** 3) * 100) / 100;
  }

  const base = $derived(
    tpl
      ? {
          cpu: parseCpuMillicores(tpl.spec.spec.resources.limits.cpu) || 2000,
          mem: memGiB(tpl.spec.spec.resources.limits.memory),
          disk: tpl.spec.spec.storage.sizeGi || 20
        }
      : { cpu: 2000, mem: 4, disk: 20 }
  );
  const presets = $derived({
    small: {
      cpu: Math.max(500, Math.round(base.cpu / 2)),
      mem: Math.min(base.mem, Math.max(0.5, Math.round((base.mem / 2) * 100) / 100)),
      disk: Math.max(5, Math.round(base.disk / 2))
    },
    recommended: base,
    large: { cpu: base.cpu * 2, mem: base.mem * 2, disk: base.disk * 2 }
  });

  function applySize(next: typeof size): void {
    size = next;
    if (next === 'custom') return;
    const p = presets[next];
    cpu = cpuText(p.cpu);
    memory = String(p.mem);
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
    while (existing.has(`${stem}-${n}`)) n++;
    if (!nameTouched) name = `${stem}-${n}`;
    dnsTouched = false;
    storageClass = tpl.spec.spec.storage.storageClass || '';
    image = tpl.spec.spec.image.default || '';
    const admin = isAdmin();
    const editableVars = admin
      ? tpl.spec.spec.variables
      : tpl.spec.spec.variables.filter((v) => v.userEditable !== false);
    const lockedVars = admin ? [] : tpl.spec.spec.variables.filter((v) => v.userEditable === false);
    variables = editableVars.map((v) => ({
      key: v.key,
      value: v.default,
      fixedKey: true,
      secret: /PASS|TOKEN|SECRET/.test(v.key),
      description: `${v.label}. ${v.description}`
    }));
    lockedVariables = lockedVars.map((v) => ({
      label: v.key,
      value: /PASS|TOKEN|SECRET/.test(v.key) ? '••••' : v.default,
      mono: true
    }));
    applySize('recommended');
  });

  $effect(() => {
    if (ownerTouched) return;
    const me = getAccess()?.userId;
    if (me && (!users.length || users.some((u) => u.id === me))) {
      ownerUserId = me;
    } else if (!ownerUserId && users[0]) {
      ownerUserId = users[0].id;
    }
    if (!ownerGroupId && groups[0]) {
      ownerGroupId = groups[0].id;
    }
  });

  $effect(() => {
    if (!loadBalancerId && loadBalancers.length) {
      loadBalancerId = (loadBalancers.find((lb) => lb.isDefault) ?? loadBalancers[0])!.id;
    }
  });

  const activeQuota = $derived.by(() => {
    if (!myQuotas || isAdmin() || quotaExempt) return null;
    if (ownerType === 'group') {
      return myQuotas.groups.find((g) => g.principalId === ownerGroupId) ?? null;
    }
    return myQuotas.user;
  });

  // The address follows the server name until you type your own.
  $effect(() => {
    const n = name.trim();
    if (!dnsTouched) dnsName = n;
  });
  const srvGame = $derived(!!tpl?.spec.spec.dns?.srv);

  const nameProblem = $derived(!name.trim() ? 'Give the server a name.' : NAME_RE.test(name.trim()) ? null : 'Lowercase letters, digits and dashes; start and end with a letter or digit.');
  const port = $derived(tpl?.spec.spec.ports[0]);
  const sizeOptions = $derived([
    { value: 'small', label: `Small · ${cpuText(presets.small.cpu)} cores, ${presets.small.mem} GiB` },
    { value: 'recommended', label: `Recommended · ${cpuText(base.cpu)} cores, ${base.mem} GiB` },
    { value: 'large', label: `Large · ${cpuText(presets.large.cpu)} cores, ${presets.large.mem} GiB` },
    { value: 'custom', label: 'Custom' }
  ]);

  /** The template's default image and the alternatives it allows (e.g. other Java versions). */
  const imageOptions = $derived.by(() => {
    if (!tpl) return [];
    const img = tpl.spec.spec.image;
    return [...new Set([img.default, ...(img.alternatives ?? [])].filter(Boolean))].map((x) => ({ value: x, label: x.split('/').pop() ?? x }));
  });
  const canSelectNode = $derived(hasPerm('node.select'));

  async function create(ev: Event): Promise<void> {
    ev.preventDefault();
    nameTouched = true;
    if (nameProblem || !tpl || !dnsValid) return;
    submitting = true;
    submitError = null;
    fieldErrors = {};
    const parsedCpu = parseFloat(cpu.replace(',', '.'));
    const cpuLimitM = Math.max(100, Math.round((Number.isFinite(parsedCpu) && parsedCpu > 0 ? parsedCpu : base.cpu / 1000) * 1000));
    const parsedMem = parseFloat(memory.replace(',', '.'));
    const memLimitMi = Math.max(128, Math.round((Number.isFinite(parsedMem) && parsedMem > 0 ? parsedMem : base.mem) * 1024));
    const tplCpuReqM = parseCpuMillicores(tpl.spec.spec.resources.requests.cpu) || 500;
    const tplMemReqMi = Math.round(parseMemoryBytes(tpl.spec.spec.resources.requests.memory) / 1024 ** 2) || 1024;
    const cpuRequestM = Math.max(1, Math.min(cpuLimitM, tplCpuReqM));
    const memRequestMi = Math.max(1, Math.min(memLimitMi, tplMemReqMi));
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
        resourceLimits: {
          cpuRequest: `${cpuRequestM}m`,
          memoryRequest: `${memRequestMi}Mi`,
          cpuLimit: `${cpuLimitM}m`,
          memoryLimit: `${memLimitMi}Mi`
        },
        startImmediately: startNow,
        ...(loadBalancerId ? { loadBalancerId } : {}),
        ...(dnsInfo
          ? {
              ...(dnsDomainId ? { dnsDomainId } : {}),
              dnsSubdomain: dnsName.trim().toLowerCase(),
              dnsName: dnsName.trim().toLowerCase(),
              dnsPublic
            }
          : {}),
        ...(isAdmin() && quotaExempt ? { quotaExempt: true } : {})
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

  const done = $derived(server ? (willStart ? server.status === 'running' : true) : false);
  const failed = $derived(server?.status === 'failed' || server?.status === 'degraded');
  const current = $derived.by(() => {
    if (!server) return 0;
    if (done) return stages.length;
    if (failed) {
      if (!server.activeNode) return Math.min(2, stages.length - 1);
      if (server.statusMessage?.includes('init') || server.statusMessage?.includes('ImagePull') || server.statusMessage?.includes('ErrImage')) {
        return Math.min(3, stages.length - 1);
      }
      return stages.length - 1;
    }
    if (!willStart) return stages.length;
    if (!server.activeNode) return Math.min(2, stages.length - 1);
    if (server.statusMessage?.includes('Installing')) return Math.min(3, stages.length - 1);
    return stages.length - 1;
  });

  function stamp(i: number): string {
    const s = Math.min((now - since) / 1000, i * 0.9 + 0.4);
    return `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, '0')}`;
  }

  $effect(() => {
    const id = createdParam;
    if (!id) return;
    since = Date.now();
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const poll = async (): Promise<void> => {
      try {
        const s = await api.get<Server>(`/servers/${encodeURIComponent(id)}`);
        if (cancelled) return;
        server = s;
        now = Date.now();
        const terminal = willStart
          ? s.status === 'running' || s.status === 'failed' || s.status === 'degraded'
          : true;
        if (terminal) return;
      } catch {
        // Retry transiently unless unmounted.
      }
      if (!cancelled) {
        timer = setTimeout(() => void poll(), 2000);
      }
    };

    void poll();
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  });

  // Stages slide in from the side they come from: forward from the right, back from the left.
  let lastStep = -1;
  let dir = $state(1);
  $effect.pre(() => {
    const s = stepIndex;
    dir = s < lastStep ? -1 : 1;
    lastStep = s;
  });
  const slideIn = (node: Element) => fly(node, { x: 56 * dir, duration: matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 320, easing: cubicOut });
</script>

{#snippet cover(t: TemplateRecord, big = false)}
  <span class="nw-cover" class:is-big={big}><GameArt name={gameOf(t.slug).name} scene={gameOf(t.slug).scene} art={gameOf(t.slug).art} steam={gameOf(t.slug).steam} seed={t.slug} large={big} /></span>
{/snippet}

<div class="nw-page">
<div class="nw-bg" aria-hidden="true"><AsciiLayer variant="contours" strength={0.20} /></div>
<div class="u-main-col">
  <div class="u-flow">
    <Steps numbered items={STEPS} current={stepIndex} failed={failed} onselect={(i) => { if (i === 0 && phase === 'setup') void goto('/servers/new'); }} />

    {#if phase === 'source'}
      <section in:slideIn class="u-flow-card" aria-labelledby="nw-title">
        <header class="u-flow-head">
          <h1 id="nw-title" class="u-flow-title">Create a server</h1>
          <p class="u-flow-lede">Pick the game it runs. Halcyon sets up ports, image and startup for you; you choose name and size next.</p>
        </header>

        {#if canImportEgg}
          <Segmented bind:value={sourceTab} items={[{ value: 'game', label: 'Start from a game' }, { value: 'egg', label: 'Import a Pterodactyl egg' }]} />
        {/if}

        {#if sourceTab === 'game'}
          <Input bind:value={query} icon="search" placeholder="Find a game" label="Game" />
          {#if loadError}
            <Callout tone="danger" word="Error">Could not load the games: {loadError}</Callout>
          {:else if !loaded}
            <ListSkeleton rows={4} icon />
          {:else if !shownTemplates.length}
            <p class="nw-none">{templates.length ? `No game matches “${query}”. Check the spelling, or import an egg.` : 'Halcyon knows no games yet. Import a Pterodactyl egg to add one.'}</p>
          {:else}
            <div class="nw-grid" role="group" aria-label="Game">
              {#each families as f, i (f.key)}
                {@const t = f.items[0]!}
                {@const on = chosenFamily?.key === f.key}
                <button type="button" style:--i={i} aria-pressed={on} class="nw-opt" class:is-on={on} onclick={() => chooseFamily(f)} ondblclick={() => f.items.length === 1 && pick(t)}>
                  {@render cover(t)}
                  <span class="nw-opt-text">
                    <strong>{f.name}</strong>
                    {#if f.items.length > 1}
                      <span>{f.items.length} editions · {f.items.map(editionName).slice(0, 3).join(', ')}{f.items.length > 3 ? ', …' : ''}</span>
                    {:else}
                      <span>{t.category} · {formatMi(parseMemoryBytes(t.spec.spec.resources.limits.memory) / 1024 ** 2)} · port {[...new Set(t.spec.spec.ports.map((p) => p.port))].join(', ')}</span>
                    {/if}
                  </span>
                  {#if f.items.length === 1 && t.source && t.source !== 'native'}<span class="nw-tag">{t.source}</span>{/if}
                  <span class="nw-radio" aria-hidden="true"></span>
                </button>
              {/each}
            </div>
            {#if chosenFamily && chosenFamily.items.length > 1}
              <div class="nw-field">
                <span class="nw-field-label" id="nw-ed-label">Edition</span>
                <div class="nw-editions" role="radiogroup" aria-labelledby="nw-ed-label">
                  {#each chosenFamily.items as e (e.id)}
                    <button type="button" role="radio" aria-checked={chosen === e.slug} class="nw-edition" class:is-on={chosen === e.slug} onclick={() => (chosen = e.slug)} ondblclick={() => pick(e)}>
                      <span class="nw-radio" aria-hidden="true"></span>
                      <span class="nw-edition-text">
                        <strong>{editionName(e)}</strong>
                        <span>{e.spec.metadata.description}</span>
                      </span>
                    </button>
                  {/each}
                </div>
              </div>
            {/if}
          {/if}
          <footer class="u-flow-foot">
            <Button variant="ghost" href="/">Cancel</Button>
            <span class="u-flow-foot-spacer"></span>
            <Button variant="primary" disabled={!chosenTpl} onclick={() => chosenTpl && pick(chosenTpl)}>{chosenTpl ? `Set up ${chosenTpl.name}` : 'Choose a game'}</Button>
          </footer>
        {:else}
          <p class="nw-help">In Pterodactyl or Pelican, open the egg and choose <em>Export</em>. Drop the JSON file here, or paste its contents.</p>
          <label class="nw-file">
            <input type="file" accept=".json,application/json" onchange={readEggFile} />
            <Icon name="upload" size={16} />
            <span>Choose egg file</span>
          </label>
          <Textarea bind:value={eggJson} label="Egg JSON" rows={8} placeholder={'{ "name": "Paper", "docker_images": { … } }'} />
          <Checkbox bind:checked={eggOverwrite} label="Overwrite existing template with the same ID" />
          {#if eggError}<Callout tone="danger" word="Not imported">{eggError}</Callout>{/if}
          <footer class="u-flow-foot">
            <Button variant="ghost" icon="chevron-left" onclick={() => (sourceTab = 'game')}>Back</Button>
            <span class="u-flow-foot-spacer"></span>
            <Button variant="primary" loading={importing} disabled={!eggJson.trim()} onclick={() => void importEgg()}>Import and continue</Button>
          </footer>
        {/if}
      </section>
    {:else if phase === 'setup'}
      {#if !tpl && loaded}
        <section in:slideIn class="u-flow-card">
          <Callout tone="danger" word="Missing">There is no game called “{templateParam}”. It may have been removed.</Callout>
          <footer class="u-flow-foot"><Button variant="ghost" icon="chevron-left" href="/servers/new">Back</Button></footer>
        </section>
      {:else if !tpl}
        <section in:slideIn class="u-flow-card"><ListSkeleton rows={5} /></section>
      {:else}
        <form in:slideIn class="u-flow-card" onsubmit={create} novalidate aria-labelledby="nw-title">
          <header class="u-flow-head">
            <h1 id="nw-title" class="u-flow-title">Set up your server</h1>
            <p class="u-flow-lede">Name it and choose how big it is. Everything here can be changed later.</p>
          </header>

          <div class="nw-picked">
            {@render cover(tpl, true)}
            <div>
              <strong>{tpl.name}</strong>
              <span>{tpl.spec.metadata.description}</span>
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
            {#if dnsInfo && exposure === 'loadbalancer' && port}
              <div oninput={() => (dnsTouched = true)}>
                <DnsNameField info={dnsInfo} bind:domainId={dnsDomainId} bind:name={dnsName} bind:isPublic={dnsPublic} bind:valid={dnsValid} srv={srvGame} port={port.port} error={fieldErrors.dnsName} />
              </div>
            {:else}
              <p class="nw-preview">
                Host name defaults to <strong class="u-mono">{name.trim() || 'server'}</strong> under your cluster domain (no internal IPs exposed).
              </p>
            {/if}
            {#if loadBalancers.length > 1 && exposure === 'loadbalancer'}
              <Select
                bind:value={loadBalancerId}
                label="Load balancer / route"
                options={loadBalancers.map((lb) => ({
                  value: lb.id,
                  label: `${lb.name}${lb.publicTarget ? ` (${lb.publicTarget})` : ''} · ports ${lb.portRangeStart}–${lb.portRangeEnd}`
                }))}
              />
            {/if}
            <div class="nw-2">
              <Select value={ownerType} label="Owner" options={[{ value: 'user', label: 'A person' }, { value: 'group', label: 'A group' }]} onchange={(v) => { ownerTouched = true; ownerType = v === 'group' ? 'group' : 'user'; }} />
              {#if ownerType === 'user'}
                <Select bind:value={ownerUserId} label="Person" onchange={() => (ownerTouched = true)} options={users.map((u) => ({ value: u.id, label: u.displayName ?? u.username }))} />
              {:else}
                <Select bind:value={ownerGroupId} label="Group" onchange={() => (ownerTouched = true)} options={groups.map((g) => ({ value: g.id, label: g.displayName }))} />
              {/if}
            </div>
            {#if activeQuota && !activeQuota.quotaDisabled}
              <Callout tone="info" word="Contingent">
                CPU running: <strong>{(activeQuota.usage.cpuMillicores / 1000).toFixed(1)}</strong>{activeQuota.cpuMillicores != null ? ` / ${(activeQuota.cpuMillicores / 1000).toFixed(1)} cores` : ' (unlimited)'}
                · Memory running: <strong>{(activeQuota.usage.memoryMib / 1024).toFixed(1)}</strong>{activeQuota.memoryMib != null ? ` / ${(activeQuota.memoryMib / 1024).toFixed(1)} GiB` : ' (unlimited)'}
                · Storage: <strong>{activeQuota.usage.storageGi}</strong>{activeQuota.storageGi != null ? ` / ${activeQuota.storageGi} GiB` : ' (unlimited)'}
              </Callout>
            {/if}
            {#if isAdmin()}
              <Switch
                label="Event / quota-exempt server"
                description="Exclude this server from the owner's contingent and lock CPU, memory, and storage specs for non-admins."
                checked={quotaExempt}
                onchange={(v) => (quotaExempt = v)}
              />
            {/if}
          </section>

          <section class="nw-sec">
            <h2>Size</h2>
            <Select value={size} label="Preset" options={sizeOptions} onchange={(v) => applySize(v as typeof size)} />
            <div class="nw-3">
              <Input bind:value={cpu} label="CPU (cores)" hint="0.5 is half a core" mono inputmode="decimal" error={fieldErrors.cpu || undefined} oninput={() => (size = 'custom')} />
              <Input bind:value={memory} label="Memory (GiB)" mono inputmode="decimal" error={fieldErrors.memory || undefined} oninput={() => (size = 'custom')} />
              <Input bind:value={disk} label="Disk (GiB)" type="number" mono error={fieldErrors.storageSizeGi || undefined} oninput={() => (size = 'custom')} />
            </div>
          </section>

          {#if variables.length || lockedVariables.length}
            <details class="nw-more">
              <summary><Icon name="chevron-right" size={14} /> Game settings <span class="u-muted">(advanced) · {variables.length + lockedVariables.length} variables</span></summary>
              <div class="nw-more-body" style="display: flex; flex-direction: column; gap: var(--space-4)">
                {#if variables.length}
                  <KeyValueEditor bind:rows={variables} keyLabel="Variable" valueLabel="Value" editableKeys={isAdmin()} />
                {/if}
                {#if lockedVariables.length}
                  <KeyValue items={lockedVariables} />
                {/if}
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
              <Select value={schedulingMode} label="Rule" disabled={!canSelectNode} options={[{ value: 'preferred', label: 'Prefer this node' }, { value: 'pinned', label: 'Only this node' }]} onchange={(v) => (schedulingMode = v === 'pinned' ? 'pinned' : 'preferred')} />
              {#if isAdmin()}
                <Select value={exposure} label="Reachable via" options={[{ value: 'loadbalancer', label: 'Load balancer' }, { value: 'nodeport', label: 'Node port' }, { value: 'hostport', label: 'Host port' }]} onchange={(v) => (exposure = v as typeof exposure)} />
              {/if}
              <Input bind:value={storageClass} label="Storage class" placeholder="Cluster default" mono />
            </div>
          </details>

          {#if submitError}<Callout tone="danger" word="Not created">{submitError}</Callout>{/if}

          <footer class="u-flow-foot">
            <Button variant="ghost" icon="chevron-left" href="/servers/new">Back</Button>
            <span class="u-flow-foot-spacer"></span>
            <Checkbox bind:checked={startNow} label="Start it right away" />
            <Button type="submit" variant="primary" loading={submitting}>{startNow ? 'Create and start' : 'Create'}</Button>
          </footer>
        </form>
      {/if}
    {:else}
      <section in:slideIn class="u-flow-card" aria-live="polite">
        <header class="u-flow-head">
  {#if done}<div class="nw-done" aria-hidden="true"><span class="nw-done-ring"></span><Icon name="check" size={22} /></div>{/if}
          <h1 class="u-flow-title">{done ? (willStart ? `${server?.name} is running` : `${server?.name} is created`) : failed ? `${server?.name} did not start` : `Setting up ${server?.name ?? '…'}`}</h1>
          <p class="u-flow-lede">{done ? 'You can leave this page; the server keeps running.' : failed ? 'Open the server to read its console and fix the cause.' : 'This takes a few seconds. You can leave the page; setup carries on.'}</p>
        </header>

        <ol class="nw-steps" style:--progress={stages.length > 1 ? Math.min(1, current / (stages.length - 1)) : 0}>
          {#each stages as st, i (st.label)}
            {@const state = failed && i === current ? 'fail' : i < current ? 'done' : i === current && !done ? 'run' : 'wait'}
            <li class="nw-step is-{state}">
              <span class="nw-step-glyph" aria-hidden="true">
                {#key state}
                  <span class="nw-glyph-in">{#if state === 'done'}<Icon name="check" size={12} />{:else if state === 'fail'}<Icon name="x" size={12} />{:else if state === 'run'}<span class="nw-spin"></span>{/if}</span>
                {/key}
              </span>
              <span class="nw-step-label">{st.label}</span>
              {#if st.detail && state !== 'wait'}<span class="nw-step-detail u-mono">{st.detail}</span>{/if}
              <span class="nw-step-time u-mono">{state === 'done' || state === 'run' ? stamp(i) : ''}</span>
            </li>
          {/each}
        </ol>

        {#if failed}
          <Callout tone={server?.status === 'degraded' ? 'warning' : 'danger'} word={server?.status === 'degraded' ? 'Degraded' : 'Failed'}>{server?.statusMessage ?? server?.clusterWarning ?? 'The server failed to start.'}</Callout>
        {/if}

        {#if server && primaryAddress(server) && (done || failed)}
          <div class="nw-addr"><span>Address</span> <CopyValue value={primaryAddress(server) ?? ''} /></div>
        {/if}

        <footer class="u-flow-foot">
          <Button variant="ghost" href="/">All servers</Button>
          <span class="u-flow-foot-spacer"></span>
          {#if server}<Button variant="primary" href={`/servers/${server.id}`}>Open console</Button>{/if}
        </footer>
      </section>
    {/if}
  </div>
</div>
</div>

<style>
  /* A quiet moving field fills the empty space around the card; it fades out towards the card. */
  .nw-page { position: relative; isolation: isolate; display: flex; flex: 1; min-width: 0; min-height: 0; }
  .nw-bg { position: absolute; inset: 0; z-index: -1; pointer-events: none; mask-image: radial-gradient(ellipse 60% 70% at 50% 40%, transparent 35%, black 85%); }
  .nw-none, .nw-help { margin: 0; font-size: 13px; color: var(--ink-muted); }
  .nw-help em { font-style: normal; color: var(--ink); }

  .nw-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--space-2); }
  /* Edition: a field like "Game" above it, one radio row per edition. */
  .nw-field { display: flex; flex-direction: column; gap: 6px; }
  .nw-field-label { font-size: 13px; font-weight: 500; color: var(--ink); }
  .nw-editions { display: flex; flex-direction: column; border-radius: var(--radius-md); background: var(--bg-000); box-shadow: inset 0 0 0 1px var(--line-strong); overflow: hidden; }
  .nw-edition { display: flex; align-items: center; gap: 12px; padding: 10px 14px; border: 0; background: transparent; color: var(--ink); font: inherit; text-align: left; cursor: pointer; transition: background-color 120ms ease; }
  .nw-edition + .nw-edition { box-shadow: inset 0 1px 0 var(--line); }
  .nw-edition:hover { background: var(--bg-200); }
  .nw-edition-text { display: flex; flex-direction: column; gap: 1px; min-width: 0; }
  .nw-edition-text strong { font-size: 14px; font-weight: 500; }
  .nw-edition-text span { font-size: 13px; color: var(--ink-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nw-edition.is-on .nw-radio { box-shadow: inset 0 0 0 5px var(--ink); }
  .nw-edition:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .nw-opt { position: relative; display: flex; align-items: center; gap: var(--space-3); min-width: 0; padding: 8px 12px 8px 8px; border: 0; border-radius: var(--radius-md); background: var(--bg-000); box-shadow: inset 0 0 0 1px var(--line-strong); color: var(--ink); font: inherit; text-align: left; cursor: pointer; transition: box-shadow 120ms ease, background-color 120ms ease; }
  .nw-opt:hover { background: var(--bg-200); }
  .nw-opt.is-on { box-shadow: inset 0 0 0 2px var(--ink); }
  .nw-opt:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .nw-opt-text { display: flex; flex-direction: column; gap: 1px; flex: 1; min-width: 0; }
  .nw-opt-text strong { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nw-opt-text span { font-size: 12px; color: var(--ink-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nw-radio { width: 16px; height: 16px; flex: none; border-radius: 50%; box-shadow: inset 0 0 0 1px var(--line-strong); }
  .nw-opt.is-on .nw-radio { box-shadow: inset 0 0 0 5px var(--ink); }
  .nw-tag { padding: 1px 6px; border-radius: var(--radius-sm); box-shadow: inset 0 0 0 1px var(--line-strong); font-size: 11px; color: var(--ink-muted); }
  .nw-cover { display: block; width: 56px; height: 40px; flex: none; border-radius: 6px; overflow: hidden; }
  .nw-cover.is-big { width: 88px; height: 56px; border-radius: 8px; }

  .nw-file { position: relative; display: inline-flex; align-items: center; gap: 8px; align-self: flex-start; height: 32px; padding: 0 12px; border-radius: var(--radius-md); box-shadow: inset 0 0 0 1px var(--control-border); font-size: 13px; cursor: pointer; }
  .nw-file input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .nw-file:focus-within { outline: 2px solid var(--focus); outline-offset: 2px; }

  .nw-picked { display: flex; align-items: center; gap: var(--space-3); }
  .nw-picked div { display: flex; flex-direction: column; min-width: 0; }
  .nw-picked span { font-size: 13px; color: var(--ink-muted); }
  .nw-sec { display: flex; flex-direction: column; gap: var(--space-3); }
  .nw-sec h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .nw-preview { margin: -4px 0 0; font-size: 13px; color: var(--ink-muted); }
  .nw-preview strong { font-weight: 500; color: var(--ink); font-size: 12px; }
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

  .nw-steps { list-style: none; margin: 0; padding: var(--space-2) 0; border-radius: var(--radius-md); background: var(--bg-000); box-shadow: inset 0 0 0 1px var(--line-strong); }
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
  .nw-addr { display: flex; align-items: center; gap: var(--space-2); font-size: 13px; color: var(--ink-muted); }

  /* Motion: short and light. */
  .nw-opt { animation: nw-rise 240ms cubic-bezier(0.2, 0.8, 0.2, 1) both; animation-delay: calc(min(var(--i, 0), 10) * 25ms); }
  .nw-opt:active { scale: 0.985; }
  .nw-opt .nw-cover { transition: scale 220ms cubic-bezier(0.34, 1.4, 0.64, 1); }
  .nw-opt.is-on .nw-cover { scale: 1.05; }
  .nw-radio { transition: box-shadow 220ms cubic-bezier(0.34, 1.6, 0.64, 1); }
  @keyframes nw-rise { from { opacity: 0; translate: 0 6px; } to { opacity: 1; translate: none; } }

  .nw-steps { position: relative; isolation: isolate; overflow: hidden; }
  .nw-steps::before, .nw-steps::after { content: ''; position: absolute; left: 25px; top: 28px; bottom: 28px; width: 2px; border-radius: 1px; background: var(--line-strong); }
  .nw-steps::after { bottom: auto; height: calc((100% - 56px) * var(--progress, 0)); background: var(--ink); transition: height 500ms cubic-bezier(0.2, 0.8, 0.2, 1); }
  .nw-step { position: relative; z-index: 1; transition: color 200ms ease; }
  .nw-step-glyph { background: var(--bg-000); transition: background-color 200ms ease, box-shadow 200ms ease; }
  .nw-glyph-in { display: grid; place-items: center; animation: nw-pop 280ms cubic-bezier(0.34, 1.6, 0.64, 1) both; }
  @keyframes nw-pop { from { opacity: 0; scale: 0.4; } to { opacity: 1; scale: 1; } }
  .nw-step.is-run { background: linear-gradient(90deg, transparent, color-mix(in srgb, var(--ink) 5%, transparent), transparent) 0 0 / 200% 100% no-repeat; animation: nw-shimmer 1.6s ease-in-out infinite; }
  @keyframes nw-shimmer { from { background-position: 150% 0; } to { background-position: -50% 0; } }
  .nw-step-detail, .nw-step-time { animation: nw-fade 200ms ease both; }
  @keyframes nw-fade { from { opacity: 0; } to { opacity: 1; } }

  .nw-done { position: relative; display: grid; place-items: center; width: 44px; height: 44px; margin: 0 auto 8px; border-radius: 50%; background: var(--success); color: var(--bg-000); animation: nw-pop 360ms cubic-bezier(0.34, 1.6, 0.64, 1) both; }
  .nw-done-ring { position: absolute; inset: 0; border-radius: 50%; box-shadow: 0 0 0 2px var(--success); animation: nw-ring 700ms 120ms ease-out both; }
  @keyframes nw-ring { from { opacity: 0.8; scale: 1; } to { opacity: 0; scale: 1.9; } }
  .nw-addr { animation: nw-rise 260ms 160ms cubic-bezier(0.2, 0.8, 0.2, 1) both; }

  @media (prefers-reduced-motion: reduce) {
    .nw-opt, .u-flow-card, .nw-glyph-in, .nw-step.is-run, .nw-done, .nw-done-ring, .nw-addr, .nw-step-detail, .nw-step-time { animation: none; }
    .nw-steps::after, .nw-opt .nw-cover { transition: none; }
  }

  @media (max-width: 720px) {
    .nw-grid, .nw-2, .nw-3 { grid-template-columns: 1fr; }
  }
</style>
