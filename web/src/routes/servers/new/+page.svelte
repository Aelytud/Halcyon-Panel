<script lang="ts">
  import { untrack } from 'svelte';
  import { goto } from '$app/navigation';
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { page } from '$app/state';
  import {
    Button,
    Callout,
    ChoiceGrid,
    Checkbox,
    CopyValue,
    FileDrop,
    ListSkeleton,
    Icon,
    Input,
    KeyValue,
    KeyValueEditor,
    SectionDisclosure,
    Segmented,
    Select,
    StartCard,
    Steps,
    Switch,
    Textarea,
    errorMessage,
    pushToast,
    type KeyValueRow,
    PageGround, Reveal, Swap
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import Contingent from '$lib/components/Contingent.svelte';
  import DnsNameField from '$lib/components/DnsNameField.svelte';
  import GameArt from '$lib/components/GameArt.svelte';
  import { gameOf } from '$lib/games.js';
  import { canRunNow, fit, isLimited, quotaOf, roomOf, tooBig, type Size } from '$lib/quota.js';
  import { BLOCKER_TEXT, parseScheduling } from '$lib/scheduling.js';
  import { getAccess, hasPerm, isAdmin } from '$lib/state/session.svelte.js';
  import {
    formatMi,
    isSecretKey,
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

  function loadAll(): void {
    loadError = null;
    loaded = false;
    void api.get<DnsInfo>('/dns').then((d) => (dnsInfo = d)).catch(() => (dnsInfo = null));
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
  }
  $effect(() => untrack(loadAll));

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

  const gameChoices = $derived(
    families.map((f) => {
      const t = f.items[0]!;
      return {
        id: f.key,
        title: f.name,
        description:
          f.items.length > 1
            ? `${f.items.length} editions`
            : `${t.category.replace(/^\w/, (c) => c.toUpperCase())}, ${formatMi(parseMemoryBytes(t.spec.spec.resources.limits.memory) / 1024 ** 2).replace('.0 ', ' ')} memory`,
        badge: f.items.length === 1 && t.source && t.source !== 'native' ? t.source : undefined
      };
    })
  );

  function chooseFamily(f: { items: TemplateRecord[] }): void {
    if (!f.items.some((t) => t.slug === chosen)) chosen = f.items[0]!.slug;
  }

  function pick(t: TemplateRecord): void {
    void goto(`/servers/new?template=${encodeURIComponent(t.slug)}`);
  }

  async function readEggFiles(files: File[]): Promise<void> {
    const file = files[0];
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
  let size = $state<'small' | 'recommended' | 'large' | 'fit' | 'custom'>('recommended');
  /** Chosen by hand: the size then stays, whatever the contingent says. */
  let sizeTouched = $state(false);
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

  /** The server's name as a host name: "Lostattack SMP" becomes "lostattack-smp". */
  function hostName(n: string): string {
    return n
      .toLowerCase()
      .replace(/ß/g, 'ss')
      .normalize('NFKD')
      .replace(/[\u0300-\u036f]/g, '')
      .replace(/[^a-z0-9]+/g, '-')
      .slice(0, 42)
      .replace(/^-+|-+$/g, '');
  }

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
  const fitted = $derived.by(() => {
    const got = fit({ cpu: base.cpu, mem: base.mem * 1024, disk: base.disk }, room);
    return { cpu: got.cpu, mem: Math.round((got.mem / 1024) * 100) / 100, disk: got.disk };
  });
  const presets = $derived({
    small: {
      cpu: Math.max(500, Math.round(base.cpu / 2)),
      mem: Math.min(base.mem, Math.max(0.5, Math.round((base.mem / 2) * 100) / 100)),
      disk: Math.max(5, Math.round(base.disk / 2))
    },
    recommended: base,
    large: { cpu: base.cpu * 2, mem: base.mem * 2, disk: base.disk * 2 },
    fit: fitted
  });

  const sizeIn = (p: { cpu: number; mem: number; disk: number }): Size => ({ cpu: p.cpu, mem: p.mem * 1024, disk: p.disk });
  const fits = (p: { cpu: number; mem: number; disk: number }): boolean => {
    const wanted = sizeIn(p);
    const got = fit(wanted, room);
    return got.cpu === wanted.cpu && got.mem === wanted.mem && got.disk === wanted.disk;
  };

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
      secret: isSecretKey(v.key),
      description: `${v.label}. ${v.description}`
    }));
    lockedVariables = lockedVars.map((v) => ({
      label: v.key,
      value: isSecretKey(v.key) ? '••••' : v.default,
      mono: true
    }));
    sizeTouched = false;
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

  /** Others create for themselves or their groups; with limits only for groups that have some too. */
  const ownerGroups = $derived(
    isAdmin() ? groups : groups.filter((g) => myQuotas?.groups.some((q) => q.principalId === g.id && (q.id || !isLimited(myQuotas?.user))))
  );
  const contingent = $derived(quotaExempt ? null : quotaOf(myQuotas, ownerType, ownerType === 'group' ? ownerGroupId : ownerUserId));
  const room = $derived(contingent ? roomOf(contingent) : null);
  /** The contingent takes no further server at all. */
  const full = $derived(room ? (room.servers < 1 ? 'You already have as many servers as your contingent allows.' : room.free.disk < 1 ? 'The disk space of your contingent is used up. Delete a server to make room.' : null) : null);
  const mustWait = $derived(room !== null && !full && !canRunNow(room));

  // The size starts with what the game wants, or with as much of it as there is room for.
  $effect(() => {
    if (!tpl || sizeTouched) return;
    void base;
    void room;
    const wait = mustWait;
    untrack(() => {
      applySize(fits(presets.recommended) ? 'recommended' : 'fit');
      if (room) startNow = !wait;
    });
  });

  // The address follows the server name until you type your own.
  $effect(() => {
    const n = hostName(name);
    if (!dnsTouched) dnsName = n;
  });
  const srvGame = $derived(!!tpl?.spec.spec.dns?.srv);

  const nameProblem = $derived(!name.trim() ? 'Give the server a name.' : name.trim().length > 60 ? 'At most 60 characters.' : null);
  const port = $derived(tpl?.spec.spec.ports[0]);
  const cores = (m: number) => `${cpuText(m)} ${cpuText(m) === '1' ? 'core' : 'cores'}`;
  const sizeOption = (value: 'small' | 'recommended' | 'large', name: string) => {
    const p = presets[value];
    const ok = fits(p);
    return { value: value as string, label: `${name}: ${cores(p.cpu)}, ${p.mem} GiB${ok ? '' : ', more than you have'}`, disabled: !ok };
  };
  const sizeOptions = $derived([
    ...(fits(base) ? [] : [{ value: 'fit', label: `${mustWait ? 'Your whole contingent' : 'All that is left'}: ${cores(fitted.cpu)}, ${fitted.mem} GiB` }]),
    sizeOption('small', 'Small'),
    sizeOption('recommended', 'Recommended'),
    sizeOption('large', 'Large'),
    { value: 'custom', label: 'Custom' }
  ]);

  const num = (text: unknown): number => Number(String(text ?? '').trim().replace(',', '.'));
  const entered = $derived<Size>({ cpu: Math.round(num(cpu) * 1000), mem: Math.round(num(memory) * 1024), disk: Math.round(num(disk)) });
  const over = $derived(tooBig(entered, room, startNow));
  const cpuProblem = $derived(num(cpu) >= 0.1 ? over.cpu : 'At least 0.1 cores.');
  const memoryProblem = $derived(num(memory) >= 0.25 ? over.mem : 'At least 0.25 GiB.');
  const diskProblem = $derived(num(disk) >= 1 ? over.disk : 'At least 1 GiB.');
  const sizeProblem = $derived(
    full ?? (Object.keys(over).length ? 'The size does not fit into your contingent.' : cpuProblem || memoryProblem || diskProblem ? 'Check the size: CPU, memory and disk need a number.' : null)
  );
  const adds = $derived({ ...entered, cpu: startNow ? entered.cpu : 0, mem: startNow ? entered.mem : 0, servers: 1 });
  /** The game was made for more than it gets here. */
  const tight = $derived(num(memory) < base.mem ? `${tpl?.name ?? 'This game'} recommends ${base.mem} GiB of memory. With less it can be slow or stop with many players or mods.` : '');
  /** Only a server behind the load balancer gets a name. */
  const takesName = $derived(Boolean(dnsInfo && exposure === 'loadbalancer' && port));
  const useDns = $derived(Boolean(takesName && dnsInfo?.enabled));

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
    if (!tpl || submitting) return;
    submitError = nameProblem ?? sizeProblem ?? (useDns && !dnsValid ? 'The address is not ready yet. Check the name above.' : null);
    if (submitError) return;
    submitting = true;
    submitError = null;
    fieldErrors = {};
    const cpuLimitM = Math.max(100, Math.round(num(cpu) * 1000));
    const memLimitMi = Math.max(128, Math.round(num(memory) * 1024));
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
        storageSizeGi: Math.max(1, Math.round(num(disk))),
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
        ...(useDns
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
  let pollError = $state<string | null>(null);
  const willStart = $derived(page.url.searchParams.get('start') !== '0');

  const waiting = $derived.by(() => (failed ? parseScheduling(server?.statusMessage) : null));
  const waitText = $derived.by(() => waiting?.blockers.map((b) => BLOCKER_TEXT[b]).join(' '));
  const stages = $derived<Stage[]>([
    { label: 'Save the server', detail: server ? `${server.k8sNamespace}/${server.slug}` : undefined },
    { label: 'Create the volume', detail: server ? `${server.storageSizeGi} GiB on ${server.storageClass}` : undefined },
    ...(willStart
      ? [
          { label: 'Schedule on a node', detail: waiting ? waitText : (server?.activeNode ?? server?.preferredNode ?? undefined) },
          { label: 'Pull the image', detail: tplOf(server)?.spec.spec.image.default },
          { label: 'Start the game', detail: server && primaryAddress(server) ? `listening on ${primaryAddress(server)}` : undefined }
        ]
      : [])
  ]);

  const problem = $derived.by(() => {
    if (!failed) return pollError ? `Halcyon does not answer: ${pollError}` : undefined;
    if (waiting) return undefined;
    return server?.statusMessage ?? server?.clusterWarning ?? 'The server failed to start.';
  });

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
        pollError = null;
        // Also after a problem: a server that waits for room starts by itself later.
        if (!willStart || s.status === 'running') return;
      } catch (err) {
        if (cancelled) return;
        pollError = errorMessage(err);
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

<PageGround variant="contours" calm>
<div class="u-main-col">
  <div class="u-flow">
    <Steps numbered items={STEPS} current={stepIndex} failed={phase === 'deploy' && failed && !waiting} onselect={(i) => { if (i === 0 && phase === 'setup') void goto('/servers/new'); }} />

    {#if phase === 'source'}
      <section in:slideIn class="u-flow-card" aria-labelledby="nw-title">
        <header class="u-flow-head">
          <h1 id="nw-title" class="u-flow-title">Create a server</h1>
          <p class="u-flow-lede">Pick the game it runs. Halcyon sets up ports, image and startup for you; you choose name and size next.</p>
        </header>

        {#if canImportEgg}
          <Segmented bind:value={sourceTab} items={[{ value: 'game', label: 'Start from a game' }, { value: 'egg', label: 'Import a Pterodactyl egg' }]} />
        {/if}

        <Swap key={sourceTab}>
        {#if sourceTab === 'game'}
          <Input bind:value={query} icon="search" placeholder="Find a game" aria-label="Find a game" />
          {#if loadError}
            <Callout tone="danger" word="Not loaded">{loadError}{#snippet action()}<Button size="sm" icon="refresh" onclick={loadAll}>Try again</Button>{/snippet}</Callout>
          {:else if !loaded}
            <ListSkeleton rows={4} icon />
          {:else if !shownTemplates.length}
            <p class="nw-none">{templates.length ? `No game matches “${query}”. Check the spelling, or import an egg.` : 'Halcyon knows no games yet. Import a Pterodactyl egg to add one.'}</p>
          {:else}
            <ChoiceGrid searchable={false} filterByCategory={false} items={gameChoices} value={chosenFamily?.key ?? ''} onchange={(key) => { const f = families.find((x) => x.key === key); if (f) chooseFamily(f); }} onconfirm={(key) => { const f = families.find((x) => x.key === key); if (f?.items.length === 1) pick(f.items[0]!); }}>
              {#snippet art(c)}{@const t = families.find((f) => f.key === c.id)?.items[0]}{#if t}{@render cover(t)}{/if}{/snippet}
            </ChoiceGrid>
            <Reveal when={chosenFamily && chosenFamily.items.length > 1}>
              <Swap key={chosenFamily?.key}>
              <ChoiceGrid label="Edition" columns={1} searchable={false} items={(chosenFamily?.items ?? []).map((e) => ({ id: e.slug, title: editionName(e), description: e.spec.metadata.description }))} value={chosen ?? ''} onchange={(slug) => (chosen = slug)} />
              </Swap>
            </Reveal>
          {/if}
          <footer class="u-flow-foot">
            <a class="u-flow-link" href="/">Cancel</a>
            <span class="u-flow-foot-spacer"></span>
            <Button variant="primary" disabled={!chosenTpl} onclick={() => chosenTpl && pick(chosenTpl)}>{chosenTpl ? `Set up ${chosenTpl.name}` : 'Choose a game'}</Button>
          </footer>
        {:else}
          <p class="nw-help">In Pterodactyl or Pelican, open the egg and choose <em>Export</em>. Drop the JSON file here, or paste its contents.</p>
          <FileDrop
            title="Drop the egg here or"
            hint="A .json file"
            accept=".json,application/json"
            multiple={false}
            onfiles={(files) => void readEggFiles(files)}
          />
          <Textarea bind:value={eggJson} label="Egg JSON" rows={8} placeholder={'{ "name": "Paper", "docker_images": { … } }'} />
          <Checkbox bind:checked={eggOverwrite} label="Replace a template with the same ID" />
          <Reveal when={eggError}><Callout tone="danger" word="Not imported">{eggError}</Callout></Reveal>
          <footer class="u-flow-foot">
            <Button variant="ghost" icon="chevron-left" onclick={() => (sourceTab = 'game')}>Back</Button>
            <span class="u-flow-foot-spacer"></span>
            <Button variant="primary" loading={importing} disabled={!eggJson.trim()} onclick={() => void importEgg()}>Import and continue</Button>
          </footer>
        {/if}
        </Swap>
      </section>
    {:else if phase === 'setup'}
      {#if !tpl && loaded && loadError}
        <section in:slideIn class="u-flow-card">
          <Callout tone="danger" word="Not loaded">{loadError}</Callout>
          <footer class="u-flow-foot"><Button variant="ghost" icon="chevron-left" href="/servers/new">Back</Button><span class="u-flow-foot-spacer"></span><Button icon="refresh" onclick={loadAll}>Try again</Button></footer>
        </section>
      {:else if !tpl && loaded}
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
              oninput={() => (nameTouched = true)}
              error={(nameTouched && nameProblem) || fieldErrors.name || undefined}
            />
            <Reveal when={dnsInfo && takesName}>
              {#if dnsInfo?.enabled && port}
              <div oninput={() => (dnsTouched = true)}>
                <DnsNameField info={dnsInfo} bind:domainId={dnsDomainId} bind:name={dnsName} bind:isPublic={dnsPublic} bind:valid={dnsValid} srv={srvGame} port={port.port} error={fieldErrors.dnsName} />
              </div>
              {:else}
                <div>
                  <span class="u-field-label">Domain</span>
                  <p class="nw-help">Players connect with the address and port. {#if isAdmin()}<a href="/settings?tab=network">Add a domain</a> to give servers a name like survival.example.com.{:else}There is no domain you may use yet.{/if}</p>
                </div>
              {/if}
            </Reveal>
            <Reveal when={loadBalancers.length > 1 && exposure === 'loadbalancer'}>
              <Select
                bind:value={loadBalancerId}
                label="Load balancer"
                options={loadBalancers.map((lb) => ({
                  value: lb.id,
                  label: `${lb.name}${lb.publicTarget ? ` (${lb.publicTarget})` : ''}, ports ${lb.portRangeStart} to ${lb.portRangeEnd}`
                }))}
              />
            </Reveal>
            {#if isAdmin()}
              <div class="nw-2">
                <Select value={ownerType} label="Owner" options={[{ value: 'user', label: 'A person' }, { value: 'group', label: 'A group' }]} onchange={(v) => { ownerTouched = true; ownerType = v === 'group' ? 'group' : 'user'; }} />
                {#if ownerType === 'user'}
                  <Select bind:value={ownerUserId} label="Person" onchange={() => (ownerTouched = true)} options={users.map((u) => ({ value: u.id, label: u.displayName ?? u.username }))} />
                {:else}
                  <Select bind:value={ownerGroupId} label="Group" onchange={() => (ownerTouched = true)} options={groups.map((g) => ({ value: g.id, label: g.displayName }))} />
                {/if}
              </div>
            {:else if ownerGroups.length}
              <Select
                value={ownerType === 'group' ? ownerGroupId : 'me'}
                label="Belongs to"
                options={[{ value: 'me', label: 'You' }, ...ownerGroups.map((g) => ({ value: g.id, label: `Everyone in ${g.displayName}` }))]}
                onchange={(v) => { ownerTouched = true; sizeTouched = false; ownerType = v === 'me' ? 'user' : 'group'; if (v !== 'me') ownerGroupId = v; }}
              />
            {/if}
            {#if isAdmin()}
              <Switch
                label="Outside the contingent"
                description="What this server uses is not taken from the contingent of its owner. Only administrators can change its size."
                checked={quotaExempt}
                onchange={(v) => (quotaExempt = v)}
              />
            {/if}
          </section>

          <section class="nw-sec">
            <h2>Size</h2>
            {#if contingent}
              <Contingent quota={contingent} {adds} title={ownerType === 'group' ? 'Contingent of the group' : 'Your contingent'} note="With this server" />
            {/if}
            <Reveal when={full}><Callout tone="warning" word="Full">{full}</Callout></Reveal>
            <Reveal when={mustWait}><Callout tone="info" word="Later">Your running servers use all CPU or memory. You can create this one now and start it once another is stopped.</Callout></Reveal>
            <Select value={size} label="Preset" options={sizeOptions} onchange={(v) => { sizeTouched = true; applySize(v as typeof size); }} />
            <div class="nw-3">
              <Input bind:value={cpu} label="CPU (cores)" hint="0.5 is half a core" type="number" step="0.5" min="0.1" mono error={fieldErrors.cpu || cpuProblem} oninput={() => { size = 'custom'; sizeTouched = true; }} />
              <Input bind:value={memory} label="Memory (GiB)" type="number" step="0.5" min="0.25" mono error={fieldErrors.memory || memoryProblem} oninput={() => { size = 'custom'; sizeTouched = true; }} />
              <Input bind:value={disk} label="Disk (GiB)" type="number" min="1" mono error={fieldErrors.storageSizeGi || diskProblem} oninput={() => { size = 'custom'; sizeTouched = true; }} />
            </div>
            <Reveal when={contingent && tight}><p class="nw-help">{tight}</p></Reveal>
          </section>

          {#if variables.length || lockedVariables.length}
            <SectionDisclosure
              title="Game settings"
              description="Advanced"
              summary={[`${variables.length + lockedVariables.length} variables`]}
            >
              <div class="nw-more-body">
                {#if variables.length}
                  <KeyValueEditor bind:rows={variables} keyLabel="Variable" valueLabel="Value" editableKeys={isAdmin()} />
                {/if}
                {#if lockedVariables.length}
                  <KeyValue items={lockedVariables} />
                {/if}
              </div>
            </SectionDisclosure>
          {/if}

          <SectionDisclosure title="Placement and network" description="Advanced">
            <div class="nw-2">
              {#if imageOptions.length > 1}
                <Select bind:value={image} label="Image" options={imageOptions} />
              {/if}
              <Select bind:value={preferredNode} label="Node" disabled={!canSelectNode} options={[{ value: '', label: 'Any node' }, ...nodes.map((n) => ({ value: n.name, label: `${n.name}${n.ready ? '' : ' (not ready)'}` }))]} />
              <Select value={schedulingMode} label="Rule" disabled={!canSelectNode} options={[{ value: 'preferred', label: 'Prefer this node' }, { value: 'pinned', label: 'Only this node' }]} onchange={(v) => (schedulingMode = v === 'pinned' ? 'pinned' : 'preferred')} />
              {#if isAdmin()}
                <Select value={exposure} label="Reachable via" options={[{ value: 'loadbalancer', label: 'Load balancer' }, { value: 'nodeport', label: 'Node port' }, { value: 'hostport', label: 'Host port' }]} onchange={(v) => (exposure = v as typeof exposure)} />
              {/if}
              {#if isAdmin()}
                <Input bind:value={storageClass} label="Storage class" placeholder="Cluster default" mono />
              {/if}
            </div>
          </SectionDisclosure>

          <Reveal when={submitError}><Callout tone="danger" word="Not created">{submitError}</Callout></Reveal>

          <footer class="u-flow-foot">
            <Button variant="ghost" icon="chevron-left" href="/servers/new">Back</Button>
            <span class="u-flow-foot-spacer"></span>
            <Checkbox bind:checked={startNow} disabled={mustWait} label="Start it right away" />
            <Button type="submit" variant="primary" loading={submitting} disabled={Boolean(full)}>{startNow ? 'Create and start' : 'Create'}</Button>
          </footer>
        </form>
      {/if}
    {:else}
      <div in:slideIn>
        <StartCard
          title={done ? (willStart ? `${server?.name} is running` : `${server?.name} is created`) : waiting ? `${server?.name} waits for a node` : failed ? `${server?.name} did not start` : `Setting up ${server?.name ?? '…'}`}
          sub={server ? [tplOf(server)?.name ?? server.templateSlug, server.activeNode].filter(Boolean).join(' · ') : undefined}
          since={since || undefined}
          state={done ? 'done' : failed && !waiting ? 'failed' : 'running'}
          word={done && !willStart ? 'Created' : waiting ? 'Waiting' : undefined}
          steps={stages.map((st, i) => ({ label: st.label, detail: i < current || (i === current && !done) ? st.detail : undefined }))}
          {current}
          problem={problem}
          note={done ? 'You can leave this page; the server keeps running.' : waiting ? 'It starts by itself once a node has room. You can leave this page.' : failed ? 'Open the server to read its console and fix the cause.' : 'You can leave the page; setup carries on.'}
        >
          {#snippet mark()}{@const t = tplOf(server)}{#if t}{@render cover(t)}{:else}<span class="nw-cover"></span>{/if}{/snippet}
          {#if server && primaryAddress(server) && (done || failed)}
            <div class="nw-addr"><span>Address</span> <CopyValue value={primaryAddress(server) ?? ''} /></div>
          {/if}
          {#snippet actions()}
            <Button size="sm" variant="ghost" href="/">All servers</Button>
            {#if server}<Button size="sm" variant="primary" href={`/servers/${server.id}`}>Open console</Button>{/if}
          {/snippet}
        </StartCard>
      </div>
    {/if}
  </div>
</div>
</PageGround>

<style>
  .nw-none, .nw-help { margin: 0; font-size: 13px; color: var(--ink-muted); }
  .nw-help a { color: var(--ink); text-decoration-color: var(--line-strong); text-underline-offset: 3px; }
  .nw-help em { font-style: normal; color: var(--ink); }

  .nw-cover { display: block; width: 56px; height: 40px; flex: none; border-radius: 6px; overflow: hidden; }
  .nw-cover.is-big { width: 88px; height: 56px; border-radius: 8px; }

  .nw-picked { display: flex; align-items: center; gap: var(--space-3); }
  .nw-picked div { display: flex; flex-direction: column; min-width: 0; }
  .nw-picked span { font-size: 13px; color: var(--ink-muted); }
  .nw-sec { display: flex; flex-direction: column; gap: var(--space-3); }
  .nw-sec h2 { margin: 0; font-size: 15px; font-weight: 600; }
  .nw-2 { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-3); }
  .nw-3 { display: grid; grid-template-columns: repeat(3, 1fr); gap: var(--space-3); }
  .nw-more-body { display: flex; flex-direction: column; gap: var(--space-4); }

  .nw-addr { display: flex; align-items: center; gap: var(--space-2); font-size: 13px; color: var(--ink-muted); }

  /* Motion: short and light. */
  @keyframes nw-rise { from { opacity: 0; translate: 0 6px; } to { opacity: 1; translate: none; } }

  .nw-addr { animation: nw-rise 260ms 160ms cubic-bezier(0.2, 0.8, 0.2, 1) both; }

  @media (prefers-reduced-motion: reduce) {
    .nw-addr { animation: none; }
  }

  @media (max-width: 720px) {
    .nw-2, .nw-3 { grid-template-columns: 1fr; }
  }
</style>
