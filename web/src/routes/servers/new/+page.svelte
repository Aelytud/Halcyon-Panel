<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Badge,
    Button,
    Callout,
    Card,
    Checkbox,
    ChoiceGrid,
    Input,
    KeyValue,
    NumberInput,
    PageHeader,
    SectionDisclosure,
    Select,
    Section,
    errorMessage,
    pushToast,
    type ChoiceItem
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { getAccess, session } from '$lib/state/session.svelte.js';
  import {
    templateColor,
    templateIcon,
    type ClusterNode,
    type Group,
    type NodesResponse,
    type Server,
    type TemplateRecord,
    type UserSummary
  } from '$lib/types/halcyon.js';

  const access = $derived(getAccess());
  const canSelectNode = $derived(session.can('node.select'));

  let templates = $state<TemplateRecord[]>([]);
  let nodes = $state<ClusterNode[]>([]);
  let groups = $state<Group[]>([]);
  let users = $state<UserSummary[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let submitting = $state(false);

  let name = $state('');
  let templateSlug = $state('');
  let selectedImage = $state('');
  let ownerType = $state<'user' | 'group'>('user');
  let ownerUserId = $state('');
  let ownerGroupId = $state('');
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let storageClass = $state('');
  let storageSizeGi = $state(20);
  let portExposure = $state<'loadbalancer' | 'nodeport' | 'hostport'>('loadbalancer');
  let cpuRequest = $state('1000m');
  let memoryRequest = $state('2Gi');
  let cpuLimit = $state('4000m');
  let memoryLimit = $state('6Gi');
  let startImmediately = $state(true);
  let envVars = $state<Record<string, string>>({});

  let placementOpen = $state(false);
  let storageOpen = $state(false);

  const selectedTemplate = $derived(templates.find((t) => t.slug === templateSlug) ?? null);

  const choiceItems = $derived<ChoiceItem[]>(
    templates.map((t) => ({
      id: t.slug,
      title: t.name,
      description: t.spec.metadata.description,
      category: t.category,
      icon: templateIcon(t.slug, t.spec.spec.runtime),
      color: templateColor(t.slug),
      badge: t.source === 'pterodactyl-egg' ? 'Egg' : t.spec.spec.runtime,
      meta: `${t.spec.spec.resources.limits.cpu} · ${t.spec.spec.resources.limits.memory} · ${t.spec.spec.storage.sizeGi}Gi`
    }))
  );

  const imageOptions = $derived.by(() => {
    if (!selectedTemplate) return [];
    const img = selectedTemplate.spec.spec.image;
    const all = [img.default, ...(img.alternatives ?? [])].filter(Boolean);
    const uniq = Array.from(new Set(all));
    return uniq.map((x) => ({ value: x, label: x }));
  });

  const userOptions = $derived(
    users.map((u) => ({
      value: u.id,
      label: `${u.username}${u.email ? ` (${u.email})` : ''}`
    }))
  );

  const groupOptions = $derived(
    groups.map((g) => ({
      value: g.id,
      label: g.authentikGroupName
    }))
  );

  const nodeOptions = $derived([
    { value: '', label: 'Auto (cluster scheduler)' },
    ...nodes.map((n) => ({ value: n.name, label: `${n.name} (${n.cpuCapacity} CPU)` }))
  ]);

  function applyTemplateDefaults(tpl: TemplateRecord): void {
    selectedImage = tpl.spec.spec.image.default || '';
    storageClass = tpl.spec.spec.storage.storageClass || '';
    storageSizeGi = tpl.spec.spec.storage.sizeGi || 20;
    cpuRequest = tpl.spec.spec.resources.requests.cpu;
    memoryRequest = tpl.spec.spec.resources.requests.memory;
    cpuLimit = tpl.spec.spec.resources.limits.cpu;
    memoryLimit = tpl.spec.spec.resources.limits.memory;

    const vars: Record<string, string> = {};
    for (const v of tpl.spec.spec.variables) {
      vars[v.key] = v.default;
    }
    envVars = vars;
  }

  $effect(() => {
    void templateSlug;
    if (selectedTemplate) {
      applyTemplateDefaults(selectedTemplate);
    }
  });

  async function loadMetadata(): Promise<void> {
    loading = true;
    try {
      const [tplList, nodeRes, grpList, userList] = await Promise.all([
        api.get<TemplateRecord[]>('/templates'),
        api.get<NodesResponse>('/nodes').catch(() => ({ clusterConnected: false, nodes: [] as ClusterNode[] })),
        api.get<Group[]>('/rbac/synced-groups').catch(() => [] as Group[]),
        api.get<UserSummary[]>('/rbac/users').catch(() => [] as UserSummary[])
      ]);
      templates = tplList;
      nodes = nodeRes.nodes;
      groups = grpList;
      users = userList;

      const requestedSlug = page.url.searchParams.get('template');
      const matched = requestedSlug ? tplList.find((t) => t.slug === requestedSlug) : undefined;
      const initial = matched ?? tplList[0];
      if (initial) {
        templateSlug = initial.slug;
        applyTemplateDefaults(initial);
      }

      if (access) {
        ownerUserId = access.userId;
      } else if (userList[0]) {
        ownerUserId = userList[0].id;
      }
      if (grpList[0]) {
        ownerGroupId = grpList[0].id;
      }
    } catch (err) {
      error = errorMessage(err);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void loadMetadata();
  });

  async function submit(ev: Event): Promise<void> {
    ev.preventDefault();
    if (!name.trim()) {
      error = 'Server name is required.';
      return;
    }
    if (!templateSlug) {
      error = 'Choose a game or VM blueprint first.';
      return;
    }
    submitting = true;
    error = null;
    try {
      const payload = {
        name: name.trim(),
        templateSlug,
        image: selectedImage || undefined,
        ownerType,
        ownerUserId: ownerType === 'user' ? ownerUserId || undefined : undefined,
        ownerGroupId: ownerType === 'group' ? ownerGroupId || undefined : undefined,
        preferredNode: canSelectNode ? preferredNode || null : null,
        schedulingMode,
        storageClass: storageClass.trim() || undefined,
        storageSizeGi: Math.max(1, Number(storageSizeGi) || 20),
        portExposure,
        envVars,
        resourceLimits: {
          cpuRequest,
          memoryRequest,
          cpuLimit,
          memoryLimit
        },
        startImmediately
      };
      const created = await api.post<Server>('/servers', payload);
      pushToast({ title: `Created ${created.name}`, tone: 'success' });
      await goto(`/servers/${created.id}`);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      submitting = false;
    }
  }
</script>

<div class="u-main-col">
  <PageHeader
    title="Deploy server"
    description="Pick a template, tune resources and environment variables, and launch onto Kubernetes."
    breadcrumbs={[{ label: 'Servers', href: '/' }, { label: 'Deploy server' }]}
  />

  <div class="u-main-body">
    {#if error}
      <Callout tone="danger" word="Deployment error">{error}</Callout>
    {/if}

    <div class="a-split">
      <form class="a-form-stack" style="max-width: none" onsubmit={submit}>
        <Section
          title="1. Choose blueprint"
          aside="Template or Pterodactyl egg"
        >
          {#if loading && templates.length === 0}
            <Card title="Loading blueprints"><p style="color: var(--ink-muted)">Fetching game templates…</p></Card>
          {:else}
            <ChoiceGrid
              items={choiceItems}
              bind:value={templateSlug}
              searchable
              filterByCategory
              columns={2}
              searchPlaceholder="Search Minecraft, Satisfactory, Ubuntu VM…"
            />
          {/if}
        </Section>

        <Section
          title="2. Identity & compute"
          aside="Container image & limits"
        >
          <Card title="Workload specification" description="Name your workload, pick the container image tag, and set memory/CPU limits.">
            <div class="a-form-stack" style="max-width: none">
              <div class="a-grid-2">
                <Input bind:value={name} label="Server name" placeholder="mc-survival" />
                {#if imageOptions.length > 0}
                  <Select bind:value={selectedImage} label="Container / VM image" options={imageOptions} mono />
                {:else}
                  <Input bind:value={selectedImage} label="Container / VM image" />
                {/if}
              </div>

              <div class="a-grid-2">
                <Input bind:value={cpuRequest} label="CPU request" placeholder="1000m" />
                <Input bind:value={cpuLimit} label="CPU limit" placeholder="4000m" />
                <Input bind:value={memoryRequest} label="Memory request" placeholder="2Gi" />
                <Input bind:value={memoryLimit} label="Memory limit" placeholder="6Gi" />
              </div>

              <Checkbox
                bind:checked={startImmediately}
                label="Boot immediately after provisioning"
                description="Automatically start the pod or VM once persistent storage binds."
              />
            </div>
          </Card>
        </Section>

        {#if selectedTemplate && selectedTemplate.spec.spec.variables.length > 0}
          <Section
            title="3. Template configuration"
            aside="{selectedTemplate.spec.spec.variables.length} variables"
          >
            <div class="h-vars-grid">
              {#each selectedTemplate.spec.spec.variables as v (v.key)}
                <div class="h-var-card">
                  <Input
                    bind:value={envVars[v.key]}
                    label={v.label}
                    hint={v.description}
                    disabled={!v.userEditable && !session.isAdmin}
                  />
                </div>
              {/each}
            </div>
          </Section>
        {/if}

        <Section
          title="4. Advanced options"
          aside="Placement, storage & network"
        >
          <div style="display: flex; flex-direction: column; gap: 12px">
            <SectionDisclosure
              title="Cluster placement & ownership"
              description="Assign group access and control which cluster node runs the workload."
              summary={[
                ownerType === 'group' ? 'Group owned' : 'Personal',
                canSelectNode ? (preferredNode || 'Auto node') : 'Scheduler managed',
                schedulingMode
              ]}
              bind:open={placementOpen}
            >
              <div class="a-form-stack" style="max-width: none">
                {#if session.isAdmin || groups.length > 0}
                  <div class="a-grid-2">
                    <Select
                      bind:value={ownerType}
                      label="Owner type"
                      options={[
                        { value: 'user', label: 'User' },
                        { value: 'group', label: 'Authentik Group' }
                      ]}
                    />
                    {#if ownerType === 'user'}
                      <Select bind:value={ownerUserId} label="Owner user" options={userOptions} />
                    {:else}
                      <Select bind:value={ownerGroupId} label="Owner group" options={groupOptions} />
                    {/if}
                  </div>
                {/if}

                {#if canSelectNode}
                  <div class="a-grid-2">
                    <Select bind:value={preferredNode} label="Preferred node" options={nodeOptions} />
                    <Select
                      bind:value={schedulingMode}
                      label="Scheduling mode"
                      options={[
                        { value: 'preferred', label: 'Preferred (soft affinity)' },
                        { value: 'pinned', label: 'Pinned (strict node)' }
                      ]}
                    />
                  </div>
                {:else}
                  <Callout tone="info" word="Automatic scheduling">
                    Cluster placement is managed automatically according to your role permissions.
                  </Callout>
                {/if}
              </div>
            </SectionDisclosure>

            <SectionDisclosure
              title="Storage volume & network exposure"
              description="Persistent volume claim size and Kubernetes Service exposure type."
              summary={[`${storageSizeGi} GiB`, storageClass || 'cluster default', portExposure]}
              bind:open={storageOpen}
            >
              <div class="a-grid-2">
                <NumberInput bind:value={storageSizeGi} label="Storage size" unit="GiB" min={1} max={2000} />
                <Input bind:value={storageClass} label="StorageClass" placeholder="Cluster default" />
                <Select
                  bind:value={portExposure}
                  label="Port exposure"
                  options={[
                    { value: 'loadbalancer', label: 'LoadBalancer (MetalLB / Cilium)' },
                    { value: 'nodeport', label: 'NodePort' },
                    { value: 'hostport', label: 'HostPort' }
                  ]}
                />
              </div>
            </SectionDisclosure>
          </div>
        </Section>

        <div style="display: flex; align-items: center; gap: 10px">
          <Button type="submit" variant="success" loading={submitting}>Deploy server</Button>
          <Button variant="ghost" href="/">Cancel</Button>
        </div>
      </form>

      <aside class="h-sticky-side">
        <Card
          title="Deployment summary"
          description={selectedTemplate ? selectedTemplate.name : 'Select a blueprint'}
        >
          {#if selectedTemplate}
            <div style="display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 12px">
              <Badge tone={templateColor(selectedTemplate.slug)}>{selectedTemplate.category}</Badge>
              <Badge tone="sky">{selectedTemplate.spec.spec.runtime}</Badge>
              {#if startImmediately}
                <Badge tone="emerald">Auto-start</Badge>
              {/if}
            </div>
            <KeyValue
              items={[
                { label: 'Name', value: name.trim() || '–', mono: true },
                { label: 'Blueprint', value: selectedTemplate.slug, mono: true },
                { label: 'Image', value: selectedImage || selectedTemplate.spec.spec.image.default, mono: true },
                { label: 'CPU', value: `${cpuRequest} / ${cpuLimit}`, mono: true },
                { label: 'Memory', value: `${memoryRequest} / ${memoryLimit}`, mono: true },
                { label: 'Disk', value: `${storageSizeGi} GiB (${storageClass})`, mono: true },
                { label: 'Network', value: portExposure },
                {
                  label: 'Ports',
                  value: selectedTemplate.spec.spec.ports.map((p) => `${p.port}/${p.protocol}`).join(', ') || 'None',
                  mono: true
                }
              ]}
            />
          {:else}
            <p style="font-size: 13px; color: var(--ink-muted)">
              Choose a template on the left to inspect its defaults, ports, and resource blueprint.
            </p>
          {/if}
        </Card>
      </aside>
    </div>
  </div>
</div>
