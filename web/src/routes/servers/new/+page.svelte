<script lang="ts">
  import { goto } from '$app/navigation';
  import {
    Button,
    Callout,
    Checkbox,
    Input,
    PageHeader,
    Select,
    pushToast
  } from '@aelytud/kronos-ui';
  import { apiFetch } from '$lib/api/halcyon.js';
  import { getMeState } from '$lib/state/session.svelte.js';
  import type {
    ClusterNode,
    Group,
    NodesResponse,
    Server,
    TemplateRecord,
    UserSummary
  } from '$lib/types/halcyon.js';

  const me = $derived(getMeState());

  let templates = $state<TemplateRecord[]>([]);
  let nodes = $state<ClusterNode[]>([]);
  let groups = $state<Group[]>([]);
  let users = $state<UserSummary[]>([]);
  let error = $state<string | null>(null);
  let submitting = $state(false);

  let name = $state('');
  let templateSlug = $state('');
  let ownerType = $state<'user' | 'group'>('user');
  let ownerUserId = $state('');
  let ownerGroupId = $state('');
  let preferredNode = $state('');
  let schedulingMode = $state<'preferred' | 'pinned'>('preferred');
  let storageClass = $state('longhorn-game-fast');
  let storageSizeGi = $state('20');
  let portExposure = $state<'loadbalancer' | 'nodeport' | 'hostport'>('loadbalancer');
  let cpuRequest = $state('1000m');
  let memoryRequest = $state('2Gi');
  let cpuLimit = $state('4000m');
  let memoryLimit = $state('6Gi');
  let startImmediately = $state(true);

  let envVars = $state<Record<string, string>>({});

  const selectedTemplate = $derived(
    templates.find((t) => t.slug === templateSlug) ?? null
  );

  const templateOptions = $derived(
    templates.map((t) => ({
      value: t.slug,
      label: `${t.name} (${t.spec.spec.runtime})`
    }))
  );

  const ownerTypeOptions = [
    { value: 'user', label: 'User' },
    { value: 'group', label: 'Authentik Group' }
  ];

  const userOptions = $derived(
    users.map((u) => ({
      value: u.id,
      label: `${u.username}${u.email ? ` (${u.email})` : ''}`
    }))
  );

  const groupOptions = $derived(
    groups.map((g) => ({
      value: g.id,
      label: g.authentik_group_name
    }))
  );

  const nodeOptions = $derived([
    { value: '', label: 'Auto (cluster scheduler)' },
    ...nodes.map((n) => ({ value: n.name, label: `${n.name} (${n.cpu_capacity} CPU)` }))
  ]);

  const schedulingOptions = [
    { value: 'preferred', label: 'Preferred (soft affinity)' },
    { value: 'pinned', label: 'Pinned (required node)' }
  ];

  const exposureOptions = [
    { value: 'loadbalancer', label: 'LoadBalancer (MetalLB / Cilium)' },
    { value: 'nodeport', label: 'NodePort' },
    { value: 'hostport', label: 'HostPort' }
  ];

  function applyTemplateDefaults(tpl: TemplateRecord): void {
    storageClass = tpl.spec.spec.storage.storageClass || 'longhorn-game-fast';
    storageSizeGi = String(tpl.spec.spec.storage.sizeGi || 20);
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
    try {
      const [tplList, nodeRes, grpList, userList] = await Promise.all([
        apiFetch<TemplateRecord[]>('/api/v1/templates'),
        apiFetch<NodesResponse>('/api/v1/nodes'),
        apiFetch<Group[]>('/api/v1/rbac/groups'),
        apiFetch<UserSummary[]>('/api/v1/rbac/users')
      ]);
      templates = tplList;
      nodes = nodeRes.nodes;
      groups = grpList;
      users = userList;

      const firstTpl = tplList[0];
      if (firstTpl) {
        templateSlug = firstTpl.slug;
        applyTemplateDefaults(firstTpl);
      }
      if (me) {
        ownerUserId = me.user_id;
      } else if (userList[0]) {
        ownerUserId = userList[0].id;
      }
      if (grpList[0]) {
        ownerGroupId = grpList[0].id;
      }
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed loading creation metadata';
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
    submitting = true;
    error = null;
    try {
      const payload = {
        name: name.trim(),
        template_slug: templateSlug,
        owner_type: ownerType,
        owner_user_id: ownerType === 'user' ? ownerUserId || undefined : undefined,
        owner_group_id: ownerType === 'group' ? ownerGroupId || undefined : undefined,
        preferred_node: preferredNode || null,
        scheduling_mode: schedulingMode,
        storage_class: storageClass,
        storage_size_gi: Math.max(1, Number(storageSizeGi) || 20),
        port_exposure: portExposure,
        env_vars: envVars,
        resource_limits: {
          cpu_request: cpuRequest,
          memory_request: memoryRequest,
          cpu_limit: cpuLimit,
          memory_limit: memoryLimit
        },
        start_immediately: startImmediately
      };
      const created = await apiFetch<Server>('/api/v1/servers', {
        method: 'POST',
        body: JSON.stringify(payload)
      });
      pushToast({ title: `Created ${created.name}`, tone: 'success' });
      await goto(`/servers/${created.id}`);
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed to create server';
    } finally {
      submitting = false;
    }
  }
</script>

<div class="u-main-col">
  <PageHeader
    title="New server"
    description="Deploy a game server or virtual machine from an Halcyon YAML template or imported Pterodactyl egg."
    breadcrumbs={[{ label: 'Servers', href: '/' }, { label: 'New server' }]}
  />

  <div class="u-main-body">
    {#if error}
      <Callout tone="danger" word="Error">{error}</Callout>
    {/if}

    <div class="a-split">
      <form class="a-form-stack" onsubmit={submit}>
        <div class="a-grid-2">
          <Input bind:value={name} label="Name" placeholder="mc-survival" />
          <Select bind:value={templateSlug} label="Template" options={templateOptions} />
        </div>

        <div class="u-section">
          <h2 class="u-section-title">Ownership</h2>
          <div class="a-grid-2">
            <Select
              value={ownerType}
              label="Assign to"
              options={ownerTypeOptions}
              onchange={(v) => {
                ownerType = v === 'group' ? 'group' : 'user';
              }}
            />
            {#if ownerType === 'user'}
              <Select bind:value={ownerUserId} label="User" options={userOptions} />
            {:else}
              <Select bind:value={ownerGroupId} label="Authentik Group" options={groupOptions} />
            {/if}
          </div>
        </div>

        <div class="u-section">
          <h2 class="u-section-title">Kubernetes Placement</h2>
          <div class="a-grid-2">
            <Select bind:value={preferredNode} label="Preferred node" options={nodeOptions} />
            <Select
              value={schedulingMode}
              label="Scheduling mode"
              options={schedulingOptions}
              onchange={(v) => {
                schedulingMode = v === 'pinned' ? 'pinned' : 'preferred';
              }}
            />
          </div>
        </div>

        <div class="u-section">
          <h2 class="u-section-title">Storage &amp; Network</h2>
          <div class="a-grid-2">
            <Input bind:value={storageClass} label="StorageClass" mono />
            <Input bind:value={storageSizeGi} label="Volume size (GiB)" type="number" mono />
          </div>

          <div class="a-grid-2">
            <Select
              value={portExposure}
              label="Port exposure"
              options={exposureOptions}
              onchange={(v) => {
                portExposure =
                  v === 'nodeport' ? 'nodeport' : v === 'hostport' ? 'hostport' : 'loadbalancer';
              }}
            />
            <div class="a-grid-2">
              <Input bind:value={cpuLimit} label="CPU limit" placeholder="4000m" mono />
              <Input bind:value={memoryLimit} label="Memory limit" placeholder="6Gi" mono />
            </div>
          </div>
        </div>

        {#if selectedTemplate && selectedTemplate.spec.spec.variables.length}
          <div class="u-section">
            <h2 class="u-section-title">Template Variables</h2>
            {#each selectedTemplate.spec.spec.variables as v (v.key)}
              <div style="display: flex; flex-direction: column; gap: 4px">
                <Input
                  value={envVars[v.key] ?? ''}
                  oninput={(ev) => {
                    envVars = { ...envVars, [v.key]: (ev.currentTarget as HTMLInputElement).value };
                  }}
                  label={`${v.label} (${v.key})`}
                  hint={v.description || undefined}
                  mono
                />
              </div>
            {/each}
          </div>
        {/if}

        <Checkbox
          bind:checked={startImmediately}
          label="Start immediately after provisioning"
          description="Creates PVC, Services, and StatefulSet with replicas set to 1."
        />

        <div style="display: flex; gap: 8px; justify-content: flex-end">
          <Button variant="ghost" onclick={() => void goto('/')}>Cancel</Button>
          <Button type="submit" variant="primary" loading={submitting}>Create server</Button>
        </div>
      </form>

      <aside style="display: flex; flex-direction: column; gap: 20px">
        <div class="u-section">
          <h2 class="u-section-title">Summary</h2>
          <dl class="u-kv">
            <dt>Template</dt>
            <dd class="is-mono">{selectedTemplate?.slug || '–'}</dd>
            <dt>Runtime</dt>
            <dd class="is-mono">{selectedTemplate?.spec.spec.runtime || '–'}</dd>
            <dt>Owner</dt>
            <dd>{ownerType}</dd>
            <dt>Node</dt>
            <dd class="is-mono">{preferredNode || 'auto'} ({schedulingMode})</dd>
            <dt>Storage</dt>
            <dd class="is-mono">{storageSizeGi} GiB · {storageClass}</dd>
            <dt>Exposure</dt>
            <dd class="is-mono">{portExposure}</dd>
          </dl>
        </div>

        {#if selectedTemplate}
          <div class="u-section">
            <h2 class="u-section-title">Template Ports</h2>
            <dl class="u-kv">
              {#each selectedTemplate.spec.spec.ports as p (p.name + p.protocol)}
                <dt>{p.name}</dt>
                <dd class="is-mono">{p.port}/{p.protocol} ({p.exposure})</dd>
              {/each}
            </dl>
          </div>
        {/if}
      </aside>
    </div>
  </div>
</div>
