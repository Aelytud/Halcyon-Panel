<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    AccessManager,
    Badge,
    Button,
    Callout,
    Card,
    Checkbox,
    Drawer,
    EmptyState,
    Input,
    NumberInput,
    PageHeader,
    Select,
    Status,
    Switch,
    Table,
    Tabs,
    errorMessage,
    pushToast,
    type TabItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { canManageAccess, isAdmin } from '$lib/state/session.svelte.js';
  import type {
    DnsDomain,
    Group,
    LoadBalancer,
    NetworkingSettings,
    PrincipalQuotaRecord,
    UserSummary
  } from '$lib/types/halcyon.js';

  const tab = $derived(page.url.searchParams.get('tab') ?? 'groups');
  function setTab(v: string): void {
    const url = new URL(page.url);
    if (v === 'groups') url.searchParams.delete('tab');
    else url.searchParams.set('tab', v);
    void goto(url, { replaceState: true, noScroll: true, keepFocus: true });
  }

  const tabs = $derived<TabItem[]>([
    { value: 'groups', label: 'Access groups' },
    ...(isAdmin()
      ? [
          { value: 'quotas', label: 'Quotas & contingents' },
          { value: 'network', label: 'Domains & load balancers' }
        ]
      : [])
  ]);

  let users = $state<UserSummary[]>([]);
  let groups = $state<Group[]>([]);
  let quotas = $state<PrincipalQuotaRecord[]>([]);
  let domains = $state<DnsDomain[]>([]);
  let loadBalancers = $state<LoadBalancer[]>([]);
  let netSettings = $state<NetworkingSettings | null>(null);
  let adminLoading = $state(false);

  async function loadAdminData(): Promise<void> {
    if (!isAdmin()) return;
    adminLoading = true;
    try {
      const [u, g, q, d, lbs, n] = await Promise.all([
        api.get<UserSummary[]>('/rbac/users').catch(() => [] as UserSummary[]),
        api.get<Group[]>('/rbac/synced-groups').catch(() => [] as Group[]),
        api.get<PrincipalQuotaRecord[]>('/admin/quotas').catch(() => [] as PrincipalQuotaRecord[]),
        api.get<DnsDomain[]>('/admin/domains').catch(() => [] as DnsDomain[]),
        api.get<LoadBalancer[]>('/admin/load-balancers').catch(() => [] as LoadBalancer[]),
        api.get<NetworkingSettings>('/admin/networking').catch(() => null)
      ]);
      users = u;
      groups = g;
      quotas = q;
      domains = d;
      loadBalancers = lbs;
      if (n) {
        netSettings = n;
        netStart = n.portRangeStart;
        netEnd = n.portRangeEnd;
        netHideIps = n.hideInternalIps;
      }
    } finally {
      adminLoading = false;
    }
  }

  $effect(() => {
    if (isAdmin() && (tab === 'quotas' || tab === 'network')) {
      void loadAdminData();
    }
  });

  // --- Quotas -------------------------------------------------------------------------
  let quotaDrawer = $state(false);
  let qTarget = $state<PrincipalQuotaRecord | null>(null);
  let qCpu = $state('');
  let qMem = $state('');
  let qStorage = $state('');
  let qMaxServers = $state('');
  let qDisabled = $state(false);
  let savingQuota = $state(false);

  function openQuotaDrawer(rec: PrincipalQuotaRecord): void {
    qTarget = rec;
    qCpu = rec.cpuMillicores != null ? String(Math.round(rec.cpuMillicores / 100) / 10) : '';
    qMem = rec.memoryMib != null ? String(Math.round((rec.memoryMib / 1024) * 10) / 10) : '';
    qStorage = rec.storageGi != null ? String(rec.storageGi) : '';
    qMaxServers = rec.maxServers != null ? String(rec.maxServers) : '';
    qDisabled = rec.quotaDisabled;
    quotaDrawer = true;
  }

  async function saveQuota(): Promise<void> {
    if (!qTarget) return;
    savingQuota = true;
    const parseOptNum = (s: string, mult: number): number | null => {
      const clean = s.trim().replace(',', '.');
      if (!clean) return null;
      const n = Number(clean);
      return Number.isFinite(n) && n >= 0 ? Math.round(n * mult) : null;
    };
    try {
      await api.put('/admin/quotas', {
        principalType: qTarget.principalType,
        principalId: qTarget.principalId,
        cpuMillicores: parseOptNum(qCpu, 1000),
        memoryMib: parseOptNum(qMem, 1024),
        storageGi: parseOptNum(qStorage, 1),
        maxServers: parseOptNum(qMaxServers, 1),
        quotaDisabled: qDisabled
      });
      await loadAdminData();
      quotaDrawer = false;
      pushToast({ title: `Quota saved for ${qTarget.principalName}`, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save quota', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingQuota = false;
    }
  }

  const groupQuotas = $derived(quotas.filter((q) => q.principalType === 'group'));
  const userQuotas = $derived(quotas.filter((q) => q.principalType === 'user'));

  function quotaLimitText(q: PrincipalQuotaRecord): string {
    if (q.quotaDisabled) return 'Quota disabled (unlimited)';
    const parts: string[] = [];
    parts.push(q.cpuMillicores != null ? `${(q.cpuMillicores / 1000).toFixed(1)} CPU` : '∞ CPU');
    parts.push(q.memoryMib != null ? `${(q.memoryMib / 1024).toFixed(1)} GiB RAM` : '∞ RAM');
    parts.push(q.storageGi != null ? `${q.storageGi} GiB Disk` : '∞ Disk');
    if (q.maxServers != null) parts.push(`${q.maxServers} servers`);
    return parts.join(' · ');
  }

  function quotaUsageText(q: PrincipalQuotaRecord): string {
    return `${(q.usage.cpuMillicores / 1000).toFixed(1)} CPU · ${(q.usage.memoryMib / 1024).toFixed(1)} GiB RAM · ${q.usage.storageGi} GiB Disk · ${q.usage.serverCount} servers`;
  }

  const quotaColumns: TableColumn<PrincipalQuotaRecord>[] = [
    { key: 'principalName', label: 'Name', render: quotaNameCell },
    { key: 'usage', label: 'Usage (CPU/RAM running · Disk all)', text: quotaUsageText },
    { key: 'limits', label: 'Contingent', text: quotaLimitText }
  ];

  // --- Global Networking --------------------------------------------------------------
  let netStart = $state(25500);
  let netEnd = $state(25999);
  let netHideIps = $state(true);
  let savingNet = $state(false);

  async function saveNetworking(): Promise<void> {
    savingNet = true;
    try {
      netSettings = await api.put<NetworkingSettings>('/admin/networking', {
        portRangeStart: Number(netStart),
        portRangeEnd: Number(netEnd),
        hideInternalIps: netHideIps
      });
      pushToast({ title: 'Networking settings saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Save failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingNet = false;
    }
  }

  // --- Load Balancers -----------------------------------------------------------------
  let lbDrawer = $state(false);
  let lbEditId = $state<string | null>(null);
  let lbName = $state('');
  let lbSlug = $state('');
  let lbInternalIp = $state('');
  let lbPublicTarget = $state('');
  let lbStart = $state(25500);
  let lbEnd = $state(25999);
  let lbDefault = $state(false);
  let lbAllUsers = $state(true);
  let lbEnabled = $state(true);
  let lbNotes = $state('');
  let savingLb = $state(false);

  function openLbDrawer(lb: LoadBalancer | null): void {
    lbEditId = lb?.id ?? null;
    lbName = lb?.name ?? '';
    lbSlug = lb?.slug ?? '';
    lbInternalIp = lb?.internalIp ?? '10.10.14.201';
    lbPublicTarget = lb?.publicTarget ?? '';
    lbStart = lb?.portRangeStart ?? netSettings?.portRangeStart ?? 25500;
    lbEnd = lb?.portRangeEnd ?? netSettings?.portRangeEnd ?? 25999;
    lbDefault = lb?.isDefault ?? loadBalancers.length === 0;
    lbAllUsers = lb?.allowAllUsers ?? true;
    lbEnabled = lb?.enabled ?? true;
    lbNotes = lb?.notes ?? '';
    lbDrawer = true;
  }

  async function saveLb(): Promise<void> {
    savingLb = true;
    try {
      const payload = {
        name: lbName.trim(),
        ...(lbEditId ? {} : { slug: lbSlug.trim() || undefined }),
        internalIp: lbInternalIp.trim(),
        publicTarget: lbPublicTarget.trim(),
        portRangeStart: Number(lbStart),
        portRangeEnd: Number(lbEnd),
        isDefault: lbDefault,
        allowAllUsers: lbAllUsers,
        enabled: lbEnabled,
        notes: lbNotes.trim()
      };
      if (lbEditId) await api.patch(`/admin/load-balancers/${lbEditId}`, payload);
      else await api.post('/admin/load-balancers', payload);
      await loadAdminData();
      lbDrawer = false;
      pushToast({ title: 'Load balancer saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save load balancer', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingLb = false;
    }
  }

  async function removeLb(lb: LoadBalancer): Promise<void> {
    try {
      await api.delete(`/admin/load-balancers/${lb.id}`);
      await loadAdminData();
      pushToast({ title: `Deleted ${lb.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Cannot delete load balancer', description: errorMessage(err), tone: 'danger' });
    }
  }

  let lbPermDrawer = $state(false);
  let lbPermTarget = $state<LoadBalancer | null>(null);
  let lbPermType = $state<'user' | 'group'>('user');
  let lbPermPrincipal = $state('');
  let savingLbPerm = $state(false);

  function openLbPermDrawer(lb: LoadBalancer): void {
    lbPermTarget = lb;
    lbPermType = 'user';
    lbPermPrincipal = '';
    lbPermDrawer = true;
  }

  async function addLbPerm(): Promise<void> {
    if (!lbPermTarget || !lbPermPrincipal) return;
    savingLbPerm = true;
    try {
      await api.put(`/admin/load-balancers/${lbPermTarget.id}/permissions`, {
        principalType: lbPermType,
        principalId: lbPermPrincipal
      });
      await loadAdminData();
      lbPermTarget = loadBalancers.find((x) => x.id === lbPermTarget?.id) ?? null;
      lbPermPrincipal = '';
      pushToast({ title: 'Load balancer permission added', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Failed to add permission', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingLbPerm = false;
    }
  }

  async function removeLbPerm(permId: string): Promise<void> {
    if (!lbPermTarget) return;
    await api.delete(`/admin/load-balancers/${lbPermTarget.id}/permissions/${permId}`);
    await loadAdminData();
    lbPermTarget = loadBalancers.find((x) => x.id === lbPermTarget?.id) ?? null;
  }

  const lbColumns: TableColumn<LoadBalancer>[] = [
    { key: 'name', label: 'Load balancer', render: lbNameCell },
    { key: 'internalIp', label: 'Internal Cilium IP', mono: true, text: (lb) => lb.internalIp ?? '—' },
    { key: 'publicTarget', label: 'Public WAN / Proxy target', mono: true, text: (lb) => lb.publicTarget || 'Panel default' },
    { key: 'ports', label: 'Port range', mono: true, text: (lb) => `${lb.portRangeStart}–${lb.portRangeEnd} (${lb.allocatedPorts} used)` }
  ];

  // --- Domains ------------------------------------------------------------------------
  let domDrawer = $state(false);
  let domEditId = $state<string | null>(null);
  let domZone = $state('');
  let domCfId = $state('');
  let domDefault = $state(false);
  let domApex = $state(false);
  let domAllUsers = $state(false);
  let domPublic = $state(true);
  let domInternal = $state(true);
  let savingDom = $state(false);
  let syncingCf = $state(false);

  function openDomDrawer(d: DnsDomain | null): void {
    domEditId = d?.id ?? null;
    domZone = d?.zone ?? '';
    domCfId = d?.cloudflareZoneId ?? '';
    domDefault = d?.isDefault ?? domains.length === 0;
    domApex = d?.allowApex ?? true;
    domAllUsers = d?.allowAllUsers ?? false;
    domPublic = d?.publicEnabled ?? true;
    domInternal = d?.internalEnabled ?? true;
    domDrawer = true;
  }

  async function saveDomain(): Promise<void> {
    savingDom = true;
    try {
      const payload = {
        ...(domEditId ? {} : { zone: domZone.trim().toLowerCase() }),
        cloudflareZoneId: domCfId.trim() || undefined,
        isDefault: domDefault,
        allowApex: domApex,
        allowAllUsers: domAllUsers,
        publicEnabled: domPublic,
        internalEnabled: domInternal
      };
      if (domEditId) await api.patch(`/admin/domains/${domEditId}`, payload);
      else await api.post('/admin/domains', payload);
      await loadAdminData();
      domDrawer = false;
      pushToast({ title: 'Domain saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save domain', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingDom = false;
    }
  }

  async function syncCloudflare(): Promise<void> {
    syncingCf = true;
    try {
      domains = await api.post<DnsDomain[]>('/admin/domains/sync-cloudflare', {});
      pushToast({ title: 'Synced Cloudflare zones', description: `${domains.length} domain(s) known.`, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Cloudflare sync failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      syncingCf = false;
    }
  }

  async function removeDomain(d: DnsDomain): Promise<void> {
    try {
      await api.delete(`/admin/domains/${d.id}`);
      await loadAdminData();
      pushToast({ title: `Deleted ${d.zone}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Cannot delete domain', description: errorMessage(err), tone: 'danger' });
    }
  }

  let domPermDrawer = $state(false);
  let domPermTarget = $state<DnsDomain | null>(null);
  let domPermType = $state<'user' | 'group'>('user');
  let domPermPrincipal = $state('');
  let domPermApex = $state(false);
  let savingDomPerm = $state(false);

  function openDomPermDrawer(d: DnsDomain): void {
    domPermTarget = d;
    domPermType = 'user';
    domPermPrincipal = '';
    domPermApex = d.allowApex;
    domPermDrawer = true;
  }

  async function addDomPerm(): Promise<void> {
    if (!domPermTarget || !domPermPrincipal) return;
    savingDomPerm = true;
    try {
      await api.put(`/admin/domains/${domPermTarget.id}/permissions`, {
        principalType: domPermType,
        principalId: domPermPrincipal,
        allowApex: domPermApex
      });
      await loadAdminData();
      domPermTarget = domains.find((x) => x.id === domPermTarget?.id) ?? null;
      domPermPrincipal = '';
      pushToast({ title: 'Domain permission saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Failed to save permission', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingDomPerm = false;
    }
  }

  async function removeDomPerm(permId: string): Promise<void> {
    if (!domPermTarget) return;
    await api.delete(`/admin/domains/${domPermTarget.id}/permissions/${permId}`);
    await loadAdminData();
    domPermTarget = domains.find((x) => x.id === domPermTarget?.id) ?? null;
  }

  const domainColumns: TableColumn<DnsDomain>[] = [
    { key: 'zone', label: 'Domain zone', render: domZoneCell },
    { key: 'scope', label: 'DNS sync', text: (d) => [d.publicEnabled ? 'Cloudflare' : null, d.internalEnabled ? 'UniFi' : null].filter(Boolean).join(' + ') || 'Off' },
    { key: 'access', label: 'Access', text: (d) => (d.allowAllUsers ? 'Everyone' : `${d.permissions.length} explicit grant(s)`) }
  ];
</script>

{#snippet quotaNameCell(q: PrincipalQuotaRecord)}
  <div style="display: flex; align-items: center; gap: 8px">
    <strong>{q.principalName}</strong>
    {#if q.quotaDisabled}<Badge>Unlimited</Badge>{/if}
  </div>
{/snippet}

{#snippet lbNameCell(lb: LoadBalancer)}
  <div style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap">
    <strong>{lb.name}</strong>
    {#if lb.isDefault}<Badge>Default</Badge>{/if}
    {#if !lb.enabled}<Badge tone="warning">Disabled</Badge>{/if}
  </div>
{/snippet}

{#snippet domZoneCell(d: DnsDomain)}
  <div style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap">
    <strong class="u-mono">{d.zone}</strong>
    {#if d.isDefault}<Badge>Default</Badge>{/if}
    {#if d.allowApex}<Badge>Apex allowed</Badge>{/if}
  </div>
{/snippet}

<div class="u-main-col">
  <PageHeader
    breadcrumbs={[{ label: 'Cluster & Access' }]}
    title="Access, quotas & networking"
    description="Manage Authentik permission groups, per-user/group contingents, connected domains, and load balancer port ranges."
  />

  <div class="u-main-body" style="display: flex; flex-direction: column; gap: 20px">
    {#if tabs.length > 1}
      <Tabs items={tabs} value={tab} onchange={setTab} />
    {/if}

    {#if tab === 'groups' || !isAdmin()}
      <AccessManager {api} canManage={canManageAccess()} />
    {:else if tab === 'quotas'}
      <Callout tone="info" word="How contingents work">
        <strong>Storage</strong> counts all non-exempt servers. <strong>CPU & memory</strong> count only running servers, so friends can keep stopped worlds. Group servers use their owning group's quota; event servers created by an admin are excluded.
      </Callout>

      <Card title="Group contingents" description="Groups set a shared budget for servers owned by that group.">
        <Table columns={quotaColumns} rows={groupQuotas} loading={adminLoading} rowKey={(q) => q.principalId}>
          {#snippet rowActions(q)}
            <Button size="sm" variant="ghost" onclick={() => openQuotaDrawer(q)}>Edit quota</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No synced groups yet" description="Groups appear once someone signs in via Authentik or creates a group server." />
          {/snippet}
        </Table>
      </Card>

      <Card title="User contingents" description="Override CPU, memory, storage, or server limits for individual users.">
        <Table columns={quotaColumns} rows={userQuotas} loading={adminLoading} rowKey={(q) => q.principalId}>
          {#snippet rowActions(q)}
            <Button size="sm" variant="ghost" onclick={() => openQuotaDrawer(q)}>Edit quota</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No users yet" description="Users appear automatically after signing in." />
          {/snippet}
        </Table>
      </Card>
    {:else if tab === 'network'}
      <Card title="DNS integrations & defaults" description="Cloudflare publishes public DNS (DNS-only); UniFi publishes internal LAN DNS so players never see cluster IPs.">
        <div style="display: flex; flex-direction: column; gap: 16px">
          <div style="display: flex; gap: 16px; flex-wrap: wrap; align-items: center">
            <span>Cloudflare API: <Status tone={netSettings?.cloudflareEnabled ? 'success' : 'warning'}>{netSettings?.cloudflareEnabled ? 'Configured' : 'Not configured'}</Status></span>
            <span>UniFi DNS API: <Status tone={netSettings?.unifiEnabled ? 'success' : 'warning'}>{netSettings?.unifiEnabled ? 'Configured' : 'Not configured'}</Status></span>
          </div>
          <div class="ac-grid-2">
            <NumberInput bind:value={netStart} label="Fallback port range start" min={1024} max={65535} />
            <NumberInput bind:value={netEnd} label="Fallback port range end" min={1024} max={65535} />
          </div>
          <Switch
            label="Hide internal cluster/LoadBalancer IPs from non-admin players"
            description="Shows only domain hostnames and external ports on server cards and network pages."
            checked={netHideIps}
            onchange={(v) => (netHideIps = v)}
          />
          <div>
            <Button size="sm" variant="primary" loading={savingNet} onclick={() => void saveNetworking()}>Save networking defaults</Button>
          </div>
        </div>
      </Card>

      <Card title="Load balancers & port ranges" description="Each LoadBalancer binds one internal Cilium IP and port range to a public WAN IP or external proxy server.">
        {#snippet aside()}
          <Button size="sm" variant="primary" icon="plus" onclick={() => openLbDrawer(null)}>Add load balancer</Button>
        {/snippet}
        <Table columns={lbColumns} rows={loadBalancers} loading={adminLoading} rowKey={(lb) => lb.id}>
          {#snippet rowActions(lb)}
            <Button size="sm" variant="ghost" onclick={() => openLbPermDrawer(lb)}>Permissions</Button>
            <Button size="sm" variant="ghost" onclick={() => openLbDrawer(lb)}>Edit</Button>
            <Button size="sm" variant="ghost" onclick={() => void removeLb(lb)}>Delete</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No load balancers configured" description="Add one (e.g. 10.10.14.201 with ports 25500–25999) for fixed router port-forwards." />
          {/snippet}
        </Table>
      </Card>

      <Card title="Connected domains" description="Control which domains and subdomains users or groups may use for their game servers.">
        {#snippet aside()}
          <div style="display: flex; gap: 8px; flex-wrap: wrap">
            {#if netSettings?.cloudflareEnabled}
              <Button size="sm" icon="refresh" loading={syncingCf} onclick={() => void syncCloudflare()}>Sync Cloudflare zones</Button>
            {/if}
            <Button size="sm" variant="primary" icon="plus" onclick={() => openDomDrawer(null)}>Add domain</Button>
          </div>
        {/snippet}
        <Table columns={domainColumns} rows={domains} loading={adminLoading} rowKey={(d) => d.id}>
          {#snippet rowActions(d)}
            <Button size="sm" variant="ghost" onclick={() => openDomPermDrawer(d)}>Permissions</Button>
            <Button size="sm" variant="ghost" onclick={() => openDomDrawer(d)}>Edit</Button>
            <Button size="sm" variant="ghost" onclick={() => void removeDomain(d)}>Delete</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No connected domains" description="Sync zones from Cloudflare or add a domain manually." />
          {/snippet}
        </Table>
      </Card>
    {/if}
  </div>
</div>

<Drawer open={quotaDrawer} title={qTarget ? `Contingent for ${qTarget.principalName}` : 'Edit contingent'} description="Leave a field blank for unlimited." width="460px" onclose={() => (quotaDrawer = false)}>
  <div class="ac-form">
    <Switch
      label="Disable quota enforcement"
      description="Allows unlimited servers, CPU, memory, and storage for this principal."
      checked={qDisabled}
      onchange={(v) => (qDisabled = v)}
    />
    <Input bind:value={qCpu} label="Running CPU limit (cores)" placeholder="e.g. 8 (blank = unlimited)" mono disabled={qDisabled} />
    <Input bind:value={qMem} label="Running memory limit (GiB)" placeholder="e.g. 16 (blank = unlimited)" mono disabled={qDisabled} />
    <Input bind:value={qStorage} label="Total storage limit (GiB)" placeholder="e.g. 100 (blank = unlimited)" mono disabled={qDisabled} />
    <Input bind:value={qMaxServers} label="Max server count" placeholder="blank = unlimited" mono disabled={qDisabled} />
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (quotaDrawer = false)}>Cancel</Button>
    <Button variant="primary" loading={savingQuota} onclick={() => void saveQuota()}>Save contingent</Button>
  {/snippet}
</Drawer>

<Drawer open={lbDrawer} title={lbEditId ? 'Edit load balancer' : 'Add load balancer'} description="Map one internal Cilium LB IP and port range to a public IP or external proxy hostname." width="480px" onclose={() => (lbDrawer = false)}>
  <div class="ac-form">
    <Input bind:value={lbName} label="Name" placeholder="Home Router (Primary)" />
    {#if !lbEditId}<Input bind:value={lbSlug} label="Slug (optional)" placeholder="primary" mono />{/if}
    <Input bind:value={lbInternalIp} label="Internal Cilium LB IP" placeholder="10.10.14.201" mono />
    <Input bind:value={lbPublicTarget} label="Public WAN IP or external proxy hostname" placeholder="play.example.com or 203.0.113.10" mono />
    <div class="ac-grid-2">
      <NumberInput bind:value={lbStart} label="Port range start" min={1024} max={65535} />
      <NumberInput bind:value={lbEnd} label="Port range end" min={1024} max={65535} />
    </div>
    <Switch label="Default load balancer" checked={lbDefault} onchange={(v) => (lbDefault = v)} />
    <Switch label="Available to all users" checked={lbAllUsers} onchange={(v) => (lbAllUsers = v)} />
    <Switch label="Enabled" checked={lbEnabled} onchange={(v) => (lbEnabled = v)} />
    <Input bind:value={lbNotes} label="Notes" optional placeholder="Router forwards 25500-25999 -> 10.10.14.201" />
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (lbDrawer = false)}>Cancel</Button>
    <Button variant="primary" loading={savingLb} disabled={!lbName.trim() || !lbInternalIp.trim()} onclick={() => void saveLb()}>Save load balancer</Button>
  {/snippet}
</Drawer>

<Drawer open={lbPermDrawer} title={lbPermTarget ? `Access to ${lbPermTarget.name}` : 'Load balancer permissions'} description="When 'Available to all users' is off, only selected users and groups may choose this load balancer." width="480px" onclose={() => (lbPermDrawer = false)}>
  {#if lbPermTarget}
    <div class="ac-form">
      {#if lbPermTarget.allowAllUsers}
        <Callout tone="info" word="Publicly available">Everyone can use this load balancer. Turn off 'Available to all users' in Edit to restrict it.</Callout>
      {/if}
      <div class="ac-grid-2">
        <Select label="Principal" value={lbPermType} options={[{ value: 'user', label: 'User' }, { value: 'group', label: 'Group' }]} onchange={(v) => { lbPermType = v === 'group' ? 'group' : 'user'; lbPermPrincipal = ''; }} />
        <Select label={lbPermType === 'user' ? 'User' : 'Group'} bind:value={lbPermPrincipal} placeholder="Choose…" options={lbPermType === 'user' ? users.map((u) => ({ value: u.id, label: u.displayName ?? u.username })) : groups.map((g) => ({ value: g.id, label: g.authentikGroupName }))} />
      </div>
      <div>
        <Button size="sm" variant="primary" disabled={!lbPermPrincipal} loading={savingLbPerm} onclick={() => void addLbPerm()}>Grant load balancer</Button>
      </div>
      {#if lbPermTarget.permissions.length}
        <ul class="ac-list">
          {#each lbPermTarget.permissions as p (p.id)}
            <li><span><strong>{p.principalName}</strong> <span class="u-muted">({p.principalType})</span></span><Button size="sm" variant="ghost" onclick={() => void removeLbPerm(p.id)}>Remove</Button></li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</Drawer>

<Drawer open={domDrawer} title={domEditId ? `Edit ${domZone}` : 'Add domain'} description="Users can create subdomains (e.g. mc.fisch.net) or apex records (lostattack.com) if enabled." width="480px" onclose={() => (domDrawer = false)}>
  <div class="ac-form">
    <Input bind:value={domZone} label="Domain zone" placeholder="halcyon.andefy.com or lostattack.com" mono disabled={Boolean(domEditId)} />
    <Input bind:value={domCfId} label="Cloudflare Zone ID (optional)" placeholder="Auto-detected from Cloudflare API" mono />
    <Switch label="Default domain" description="New servers default to <servername>.<zone>." checked={domDefault} onchange={(v) => (domDefault = v)} />
    <Switch label="Allow root / apex address (no subdomain)" description="Lets permitted users bind the root domain directly (e.g. lostattack.com)." checked={domApex} onchange={(v) => (domApex = v)} />
    <Switch label="Available to all users" description="When off, only users or groups explicitly granted below may pick this domain." checked={domAllUsers} onchange={(v) => (domAllUsers = v)} />
    <Switch label="Sync public records via Cloudflare" checked={domPublic} onchange={(v) => (domPublic = v)} />
    <Switch label="Sync internal LAN records via UniFi" checked={domInternal} onchange={(v) => (domInternal = v)} />
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (domDrawer = false)}>Cancel</Button>
    <Button variant="primary" loading={savingDom} disabled={!domZone.trim()} onclick={() => void saveDomain()}>Save domain</Button>
  {/snippet}
</Drawer>

<Drawer open={domPermDrawer} title={domPermTarget ? `Permissions for ${domPermTarget.zone}` : 'Domain permissions'} description="Choose which users and groups can use this domain." width="480px" onclose={() => (domPermDrawer = false)}>
  {#if domPermTarget}
    <div class="ac-form">
      {#if domPermTarget.allowAllUsers}
        <Callout tone="info" word="Open to everyone">Everyone can create subdomains on this domain. Turn off 'Available to all users' in Edit to restrict it.</Callout>
      {/if}
      <div class="ac-grid-2">
        <Select label="Principal" value={domPermType} options={[{ value: 'user', label: 'User' }, { value: 'group', label: 'Group' }]} onchange={(v) => { domPermType = v === 'group' ? 'group' : 'user'; domPermPrincipal = ''; }} />
        <Select label={domPermType === 'user' ? 'User' : 'Group'} bind:value={domPermPrincipal} placeholder="Choose…" options={domPermType === 'user' ? users.map((u) => ({ value: u.id, label: u.displayName ?? u.username })) : groups.map((g) => ({ value: g.id, label: g.authentikGroupName }))} />
      </div>
      {#if domPermTarget.allowApex}
        <Checkbox bind:checked={domPermApex} label="Also allow binding the root domain (apex)" />
      {/if}
      <div>
        <Button size="sm" variant="primary" disabled={!domPermPrincipal} loading={savingDomPerm} onclick={() => void addDomPerm()}>Save domain permission</Button>
      </div>
      {#if domPermTarget.permissions.length}
        <ul class="ac-list">
          {#each domPermTarget.permissions as p (p.id)}
            <li>
              <span><strong>{p.principalName}</strong> <span class="u-muted">({p.principalType}{p.allowApex ? ', apex allowed' : ''})</span></span>
              <Button size="sm" variant="ghost" onclick={() => void removeDomPerm(p.id)}>Remove</Button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</Drawer>

<style>
  .ac-form { display: flex; flex-direction: column; gap: 14px; }
  .ac-grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .ac-list { list-style: none; margin: 4px 0 0; padding: 0; border-top: 1px solid var(--line); }
  .ac-list li { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 8px 0; border-bottom: 1px solid var(--line); font-size: 13px; }
  @media (max-width: 640px) { .ac-grid-2 { grid-template-columns: 1fr; } }
</style>
