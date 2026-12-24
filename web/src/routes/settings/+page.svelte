<script lang="ts">
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Badge,
    Button,
    Callout,
    Card,
    ConfirmDialog,
    Drawer,
    EmptyState,
    Input,
    NumberInput,
    PageHeader,
    PageLayout,
    ResourceAccess,
    Section,
    Select,
    SettingRow,
    StickySaveBar,
    Switch,
    Table,
    Tabs,
    errorMessage,
    pushToast,
    type AccessGrantPayload,
    type AccessGrantRow,
    type AccessPrincipalOption,
    type TabItem,
    type TableColumn
  } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { isAdmin } from '$lib/state/session.svelte.js';
  import type {
    DnsDomain,
    DnsInfo,
    Group,
    LoadBalancer,
    NetworkingSettings,
    PrincipalQuotaRecord,
    UserSummary
  } from '$lib/types/halcyon.js';

  const tab = $derived(page.url.searchParams.get('tab') === 'network' ? 'network' : 'quotas');
  function setTab(v: string): void {
    const url = new URL(page.url);
    if (v === 'quotas') url.searchParams.delete('tab');
    else url.searchParams.set('tab', v);
    void goto(url, { replaceState: true, noScroll: true, keepFocus: true });
  }

  const tabs: TabItem[] = [
    { value: 'quotas', label: 'Quotas & contingents' },
    { value: 'network', label: 'Domains & load balancers' }
  ];

  let users = $state<UserSummary[]>([]);
  let groups = $state<Group[]>([]);
  let quotas = $state<PrincipalQuotaRecord[]>([]);
  let domains = $state<DnsDomain[]>([]);
  let loadBalancers = $state<LoadBalancer[]>([]);
  let netSettings = $state<NetworkingSettings | null>(null);
  let dnsInfo = $state<DnsInfo | null>(null);
  let adminLoading = $state(false);

  // Port range form (explicit StickySaveBar)
  let netStart = $state(25500);
  let netEnd = $state(25999);
  let netHideIps = $state(true);
  let savingNet = $state(false);

  const netDirty = $derived(
    netSettings !== null &&
      (Number(netStart) !== netSettings.portRangeStart || Number(netEnd) !== netSettings.portRangeEnd)
  );

  async function loadAdminData(): Promise<void> {
    if (!isAdmin()) return;
    adminLoading = true;
    try {
      // The group list also picks up new groups from Authentik, so the contingents wait for it.
      const groupList = api.get<Group[]>('/rbac/synced-groups').catch(() => [] as Group[]);
      const [u, g, q, d, lbs, n, dns] = await Promise.all([
        api.get<UserSummary[]>('/rbac/users').catch(() => [] as UserSummary[]),
        groupList,
        groupList
          .then(() => api.get<PrincipalQuotaRecord[]>('/admin/quotas'))
          .catch(() => [] as PrincipalQuotaRecord[]),
        api.get<DnsDomain[]>('/admin/domains').catch(() => [] as DnsDomain[]),
        api.get<LoadBalancer[]>('/admin/load-balancers').catch(() => [] as LoadBalancer[]),
        api.get<NetworkingSettings>('/admin/networking').catch(() => null),
        api.get<DnsInfo>('/dns').catch(() => null)
      ]);
      users = u;
      groups = g;
      quotas = q;
      domains = d;
      loadBalancers = lbs;
      dnsInfo = dns;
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
    if (isAdmin()) void loadAdminData();
  });

  const principalOptions = $derived<AccessPrincipalOption[]>([
    ...users.map((u) => ({
      id: u.id,
      label: u.displayName ?? u.username,
      kind: 'user' as const,
      hint: u.username
    })),
    ...groups.map((g) => ({
      id: g.id,
      label: g.authentikGroupName,
      kind: 'group' as const
    }))
  ]);

  // --- Quotas -------------------------------------------------------------------------
  let quotaDrawer = $state(false);
  let qTarget = $state<PrincipalQuotaRecord | null>(null);
  let qCpu = $state('');
  let qMem = $state('');
  let qStorage = $state('');
  let qMaxServers = $state('');
  let qDisabled = $state(false);
  let savingQuota = $state(false);

  /** Set while adding a contingent: the drawer then starts with the choice of the group or user. */
  let qAdd = $state<'group' | 'user' | null>(null);
  let qRemove = $state<PrincipalQuotaRecord | null>(null);
  const qAddOptions = $derived(
    quotas
      .filter((q) => q.principalType === qAdd && !q.id)
      .map((q) => ({ value: q.principalId, label: q.principalName }))
  );

  function openAddQuota(kind: 'group' | 'user'): void {
    qAdd = kind;
    qTarget = null;
    qCpu = qMem = qStorage = qMaxServers = '';
    qDisabled = false;
    quotaDrawer = true;
  }

  async function removeQuota(rec: PrincipalQuotaRecord): Promise<void> {
    try {
      await api.delete(`/admin/quotas/${rec.id}`);
      await loadAdminData();
      pushToast({ title: `Contingent of ${rec.principalName} removed`, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not remove contingent', description: errorMessage(err), tone: 'danger' });
    }
  }

  function openQuotaDrawer(rec: PrincipalQuotaRecord): void {
    qTarget = rec;
    qCpu = rec.cpuMillicores != null ? String(Math.round(rec.cpuMillicores / 100) / 10) : '';
    qMem = rec.memoryMib != null ? String(Math.round((rec.memoryMib / 1024) * 10) / 10) : '';
    qStorage = rec.storageGi != null ? String(rec.storageGi) : '';
    qMaxServers = rec.maxServers != null ? String(rec.maxServers) : '';
    qDisabled = rec.quotaDisabled;
    qAdd = null;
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

  const groupQuotas = $derived(quotas.filter((q) => q.principalType === 'group' && q.id));
  const userQuotas = $derived(quotas.filter((q) => q.principalType === 'user' && q.id));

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
  async function saveNetworkingPorts(): Promise<void> {
    savingNet = true;
    try {
      netSettings = await api.put<NetworkingSettings>('/admin/networking', {
        portRangeStart: Number(netStart),
        portRangeEnd: Number(netEnd),
        hideInternalIps: netHideIps
      });
      pushToast({ title: 'Port defaults saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Save failed', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingNet = false;
    }
  }

  function discardNetworkingPorts(): void {
    if (!netSettings) return;
    netStart = netSettings.portRangeStart;
    netEnd = netSettings.portRangeEnd;
  }

  async function toggleHideIps(next: boolean): Promise<void> {
    const prev = netHideIps;
    netHideIps = next;
    try {
      netSettings = await api.put<NetworkingSettings>('/admin/networking', {
        portRangeStart: netSettings?.portRangeStart ?? Number(netStart),
        portRangeEnd: netSettings?.portRangeEnd ?? Number(netEnd),
        hideInternalIps: next
      });
      pushToast({ title: next ? 'Internal IPs hidden from players' : 'Internal IPs visible', tone: 'success' });
    } catch (err) {
      netHideIps = prev;
      pushToast({ title: 'Update failed', description: errorMessage(err), tone: 'danger' });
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
  let deleteLbTarget = $state<LoadBalancer | null>(null);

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

  async function confirmRemoveLb(): Promise<void> {
    if (!deleteLbTarget) return;
    const target = deleteLbTarget;
    deleteLbTarget = null;
    try {
      await api.delete(`/admin/load-balancers/${target.id}`);
      await loadAdminData();
      pushToast({ title: `Deleted ${target.name}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Cannot delete load balancer', description: errorMessage(err), tone: 'danger' });
    }
  }

  let lbPermTargetId = $state<string | null>(null);
  const lbPermTarget = $derived(loadBalancers.find((x) => x.id === lbPermTargetId) ?? null);
  const lbPermGrants = $derived<AccessGrantRow[]>(
    (lbPermTarget?.permissions ?? []).map((p) => ({
      id: p.id,
      kind: p.principalType,
      principalId: p.principalId,
      label: p.principalName,
      summary: 'May bind this load balancer'
    }))
  );

  async function saveLbGrant(payload: AccessGrantPayload): Promise<void> {
    if (!lbPermTarget) return;
    try {
      await api.put(`/admin/load-balancers/${lbPermTarget.id}/permissions`, {
        principalType: payload.kind,
        principalId: payload.principalId
      });
      await loadAdminData();
      pushToast({ title: 'Load balancer permission saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Failed to save permission', description: errorMessage(err), tone: 'danger' });
      throw err;
    }
  }

  async function removeLbGrant(grant: AccessGrantRow): Promise<void> {
    if (!lbPermTarget) return;
    await api.delete(`/admin/load-balancers/${lbPermTarget.id}/permissions/${grant.id}`);
    await loadAdminData();
    pushToast({ title: 'Permission removed', tone: 'info' });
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
  let deleteDomTarget = $state<DnsDomain | null>(null);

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

  async function confirmRemoveDom(): Promise<void> {
    if (!deleteDomTarget) return;
    const target = deleteDomTarget;
    deleteDomTarget = null;
    try {
      await api.delete(`/admin/domains/${target.id}`);
      await loadAdminData();
      pushToast({ title: `Deleted ${target.zone}`, tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Cannot delete domain', description: errorMessage(err), tone: 'danger' });
    }
  }

  let domPermTargetId = $state<string | null>(null);
  const domPermTarget = $derived(domains.find((x) => x.id === domPermTargetId) ?? null);
  const domPermGrants = $derived<AccessGrantRow[]>(
    (domPermTarget?.permissions ?? []).map((p) => ({
      id: p.id,
      kind: p.principalType,
      principalId: p.principalId,
      label: p.principalName,
      summary: p.allowApex ? 'Subdomains + root apex' : 'Subdomains only',
      flags: { allowApex: p.allowApex }
    }))
  );

  async function saveDomGrant(payload: AccessGrantPayload): Promise<void> {
    if (!domPermTarget) return;
    try {
      await api.put(`/admin/domains/${domPermTarget.id}/permissions`, {
        principalType: payload.kind,
        principalId: payload.principalId,
        allowApex: Boolean(payload.flags.allowApex)
      });
      await loadAdminData();
      pushToast({ title: 'Domain permission saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Failed to save permission', description: errorMessage(err), tone: 'danger' });
      throw err;
    }
  }

  async function removeDomGrant(grant: AccessGrantRow): Promise<void> {
    if (!domPermTarget) return;
    await api.delete(`/admin/domains/${domPermTarget.id}/permissions/${grant.id}`);
    await loadAdminData();
    pushToast({ title: 'Permission removed', tone: 'info' });
  }

  const domainColumns: TableColumn<DnsDomain>[] = [
    { key: 'zone', label: 'Domain zone', render: domZoneCell },
    { key: 'scope', label: 'DNS sync', text: (d) => [d.publicEnabled ? 'Cloudflare' : null, d.internalEnabled ? 'UniFi' : null].filter(Boolean).join(' + ') || 'Off' },
    { key: 'access', label: 'Access', text: (d) => (d.allowAllUsers ? 'Everyone' : `${d.permissions.length} explicit grant(s)`) }
  ];
</script>

{#snippet quotaNameCell(q: PrincipalQuotaRecord)}
  <div class="st-cell">
    <strong>{q.principalName}</strong>
    {#if q.quotaDisabled}<Badge>Unlimited</Badge>{/if}
  </div>
{/snippet}

{#snippet lbNameCell(lb: LoadBalancer)}
  <div class="st-cell">
    <strong>{lb.name}</strong>
    {#if lb.isDefault}<Badge>Default</Badge>{/if}
    {#if !lb.enabled}<Badge tone="warning">Disabled</Badge>{/if}
  </div>
{/snippet}

{#snippet domZoneCell(d: DnsDomain)}
  <div class="st-cell">
    <strong class="u-mono">{d.zone}</strong>
    {#if d.isDefault}<Badge>Default</Badge>{/if}
    {#if d.allowApex}<Badge>Apex allowed</Badge>{/if}
  </div>
{/snippet}

<PageLayout variant="settings">
  {#snippet header()}
    <PageHeader
      breadcrumbs={[{ label: 'System' }]}
      title="Settings"
      description="Manage user/group contingents, connected domains, and load balancer port ranges."
    />
  {/snippet}

  {#if !isAdmin()}
    <Callout tone="warning" word="Restricted">Only Halcyon administrators can edit quotas and networking settings.</Callout>
  {:else}
    <Tabs items={tabs} value={tab} onchange={setTab} />

    {#if tab === 'quotas'}
      <Callout tone="info" word="How contingents work">
        <strong>Storage</strong> counts all non-exempt servers. <strong>CPU & memory</strong> count only running servers, so friends can keep stopped worlds. Group servers use their owning group's quota; event servers created by an admin are excluded.
      </Callout>

      <Card title="Group contingents" description="Groups set a shared budget for servers owned by that group.">
        {#snippet aside()}
          <Button size="sm" variant="secondary" icon="plus" onclick={() => openAddQuota('group')}>Add group</Button>
        {/snippet}
        <Table columns={quotaColumns} rows={groupQuotas} loading={adminLoading} rowKey={(q) => q.principalId}>
          {#snippet rowActions(q)}
            <Button size="sm" variant="ghost" onclick={() => openQuotaDrawer(q)}>Edit</Button>
            <Button size="sm" variant="ghost" onclick={() => (qRemove = q)}>Remove</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No group limits" description="Groups without a contingent are unlimited." />
          {/snippet}
        </Table>
      </Card>

      <Card title="User contingents" description="Override CPU, memory, storage, or server limits for individual users.">
        {#snippet aside()}
          <Button size="sm" variant="secondary" icon="plus" onclick={() => openAddQuota('user')}>Add user</Button>
        {/snippet}
        <Table columns={quotaColumns} rows={userQuotas} loading={adminLoading} rowKey={(q) => q.principalId}>
          {#snippet rowActions(q)}
            <Button size="sm" variant="ghost" onclick={() => openQuotaDrawer(q)}>Edit</Button>
            <Button size="sm" variant="ghost" onclick={() => (qRemove = q)}>Remove</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No user limits" description="Users without their own contingent get the highest one of their groups." />
          {/snippet}
        </Table>
      </Card>
    {:else}
      <Section title="DNS integrations & defaults">
        <SettingRow
          title="Hide internal cluster/LoadBalancer IPs from non-admin players"
          description="Shows only domain hostnames and external ports on server cards and network pages."
        >
          <Switch label="Hide internal IPs" hideLabel checked={netHideIps} onchange={(v) => void toggleHideIps(v)} />
        </SettingRow>
      </Section>

      <Section title="Server names">
        <p class="st-lede">A server can have a name like survival.example.com instead of an address and port.</p>
        <dl class="st-names">
          <div>
            <dt>At home</dt>
            <dd>
              {#if !dnsInfo?.enabled}No names yet. Connect a domain below first.
              {:else if netSettings?.unifiEnabled}Halcyon enters the names in the UniFi gateway.
              {:else if dnsInfo?.internal}Halcyon marks them in the cluster and ExternalDNS enters them in the home network's DNS.
              {:else}Not published. Players at home connect with address and port.{/if}
            </dd>
          </div>
          <div>
            <dt>On the internet</dt>
            <dd>
              {#if !dnsInfo?.enabled}No names yet. Connect a domain below first.
              {:else if netSettings?.cloudflareEnabled}Halcyon enters the names at Cloudflare.
              {:else if dnsInfo?.public}Halcyon marks them in the cluster and ExternalDNS enters them in public DNS.
              {:else}Not published. Friends outside connect with your public address and the server's port.{/if}
            </dd>
          </div>
        </dl>
      </Section>

      <Section title="Default ports">
        <p class="st-lede">New servers get a free port from this range unless their load balancer has its own.</p>
        <div class="st-grid-2">
          <NumberInput bind:value={netStart} label="First port" min={1024} max={65535} />
          <NumberInput bind:value={netEnd} label="Last port" min={1024} max={65535} />
        </div>
      </Section>

      <Card title="Load balancers & port ranges" description="Each LoadBalancer binds one internal Cilium IP and port range to a public WAN IP or external proxy server.">
        {#snippet aside()}
          <Button size="sm" variant="primary" icon="plus" onclick={() => openLbDrawer(null)}>Add load balancer</Button>
        {/snippet}
        <Table columns={lbColumns} rows={loadBalancers} loading={adminLoading} rowKey={(lb) => lb.id}>
          {#snippet rowActions(lb)}
            <Button size="sm" variant="ghost" onclick={() => (lbPermTargetId = lb.id)}>Permissions</Button>
            <Button size="sm" variant="ghost" onclick={() => openLbDrawer(lb)}>Edit</Button>
            <Button size="sm" variant="danger" onclick={() => (deleteLbTarget = lb)}>Delete</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No load balancers configured" description="Add one (e.g. 10.10.14.201 with ports 25500–25999) for fixed router port-forwards." />
          {/snippet}
        </Table>
      </Card>

      <Card title="Connected domains" description="Control which domains and subdomains users or groups may use for their game servers.">
        {#snippet aside()}
          <div class="st-cell">
            {#if netSettings?.cloudflareEnabled}
              <Button size="sm" icon="refresh" loading={syncingCf} onclick={() => void syncCloudflare()}>Sync Cloudflare zones</Button>
            {/if}
            <Button size="sm" variant="primary" icon="plus" onclick={() => openDomDrawer(null)}>Add domain</Button>
          </div>
        {/snippet}
        <Table columns={domainColumns} rows={domains} loading={adminLoading} rowKey={(d) => d.id}>
          {#snippet rowActions(d)}
            <Button size="sm" variant="ghost" onclick={() => (domPermTargetId = d.id)}>Permissions</Button>
            <Button size="sm" variant="ghost" onclick={() => openDomDrawer(d)}>Edit</Button>
            <Button size="sm" variant="danger" onclick={() => (deleteDomTarget = d)}>Delete</Button>
          {/snippet}
          {#snippet empty()}
            <EmptyState title="No connected domains" description="Sync zones from Cloudflare or add a domain manually." />
          {/snippet}
        </Table>
      </Card>
    {/if}
  {/if}

  {#snippet footer()}
    {#if tab === 'network'}
      <StickySaveBar
        dirty={netDirty}
        saving={savingNet}
        summary="Unsaved fallback port range changes"
        onsave={() => void saveNetworkingPorts()}
        ondiscard={discardNetworkingPorts}
      />
    {/if}
  {/snippet}
</PageLayout>

<Drawer open={quotaDrawer} size="md" title={qAdd ? `Add ${qAdd} contingent` : `Contingent for ${qTarget?.principalName ?? ''}`} description="Leave a field blank for unlimited." onclose={() => (quotaDrawer = false)}>
  <div class="st-stack">
    {#if qAdd}
      <Select
        label={qAdd === 'group' ? 'Group' : 'User'}
        value={qTarget?.principalId ?? ''}
        placeholder={qAdd === 'group' ? 'Choose a group from Authentik' : 'Choose a user'}
        options={qAddOptions}
        onchange={(v) => (qTarget = quotas.find((q) => q.principalId === v && q.principalType === qAdd) ?? null)}
      />
    {/if}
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
    <Button variant="primary" loading={savingQuota} disabled={!qTarget} onclick={() => void saveQuota()}>Save contingent</Button>
  {/snippet}
</Drawer>

<Drawer open={lbDrawer} size="md" title={lbEditId ? 'Edit load balancer' : 'Add load balancer'} description="Map one internal Cilium LB IP and port range to a public IP or external proxy hostname." onclose={() => (lbDrawer = false)}>
  <div class="st-stack">
    <Input bind:value={lbName} label="Name" placeholder="Home Router (Primary)" />
    {#if !lbEditId}<Input bind:value={lbSlug} label="Slug (optional)" placeholder="primary" mono />{/if}
    <Input bind:value={lbInternalIp} label="Internal Cilium LB IP" placeholder="10.10.14.201" mono />
    <Input bind:value={lbPublicTarget} label="Public WAN IP or external proxy hostname" placeholder="play.example.com or 203.0.113.10" mono />
    <div class="st-grid-2">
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

<Drawer open={lbPermTarget !== null} size="lg" title={lbPermTarget ? `Access to ${lbPermTarget.name}` : 'Load balancer permissions'} description="When 'Available to all users' is off, only selected users and groups may choose this load balancer." onclose={() => (lbPermTargetId = null)}>
  {#if lbPermTarget}
    <ResourceAccess
      title="Load balancer access"
      callout={lbPermTarget.allowAllUsers ? "Everyone can use this load balancer. Turn off 'Available to all users' in Edit to restrict it." : undefined}
      calloutWord="Publicly available"
      grants={lbPermGrants}
      principals={principalOptions}
      onsave={saveLbGrant}
      onremove={removeLbGrant}
    />
  {/if}
</Drawer>

<Drawer open={domDrawer} size="md" title={domEditId ? `Edit ${domZone}` : 'Add domain'} description="Users can create subdomains (e.g. mc.fisch.net) or apex records (lostattack.com) if enabled." onclose={() => (domDrawer = false)}>
  <div class="st-stack">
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

<Drawer open={domPermTarget !== null} size="lg" title={domPermTarget ? `Permissions for ${domPermTarget.zone}` : 'Domain permissions'} description="Choose which users and groups can use this domain." onclose={() => (domPermTargetId = null)}>
  {#if domPermTarget}
    <ResourceAccess
      title="Domain access"
      callout={domPermTarget.allowAllUsers ? "Everyone can create subdomains on this domain. Turn off 'Available to all users' in Edit to restrict it." : undefined}
      calloutWord="Open to everyone"
      grants={domPermGrants}
      principals={principalOptions}
      extraFlags={domPermTarget.allowApex ? [{ key: 'allowApex', label: 'Also allow binding the root domain (apex)' }] : []}
      onsave={saveDomGrant}
      onremove={removeDomGrant}
    />
  {/if}
</Drawer>

<ConfirmDialog
  open={qRemove !== null}
  tone="danger"
  title={`Remove the contingent of ${qRemove?.principalName ?? ''}?`}
  description={qRemove?.principalType === 'group' ? 'The group is unlimited again.' : 'The highest contingent of the groups applies again.'}
  confirmLabel="Remove"
  onclose={() => (qRemove = null)}
  onconfirm={() => {
    const rec = qRemove;
    qRemove = null;
    if (rec) void removeQuota(rec);
  }}
/>

<ConfirmDialog
  open={deleteLbTarget !== null}
  tone="danger"
  title={`Delete load balancer ${deleteLbTarget?.name ?? ''}?`}
  description="Servers using this load balancer will lose their external route assignment."
  confirmLabel="Delete"
  onclose={() => (deleteLbTarget = null)}
  onconfirm={() => void confirmRemoveLb()}
/>

<ConfirmDialog
  open={deleteDomTarget !== null}
  tone="danger"
  title={`Delete domain ${deleteDomTarget?.zone ?? ''}?`}
  description="Players will no longer be able to pick this domain for server hostnames."
  confirmLabel="Delete"
  onclose={() => (deleteDomTarget = null)}
  onconfirm={() => void confirmRemoveDom()}
/>

<style>
  .st-cell { display: flex; align-items: center; gap: var(--space-2); flex-wrap: wrap; }
  .st-stack { display: flex; flex-direction: column; gap: var(--space-4); }
  .st-lede { margin: 0 0 var(--space-3); font-size: 14px; line-height: 20px; color: var(--ink-muted); }
  .st-names { margin: 0; border-top: 1px solid var(--line); font-size: 14px; line-height: 20px; }
  .st-names > div { display: grid; grid-template-columns: 160px minmax(0, 1fr); gap: var(--space-1) var(--space-4); padding: var(--space-3) 0; border-bottom: 1px solid var(--line); }
  .st-names dt { font-weight: 500; }
  .st-names dd { margin: 0; color: var(--ink-muted); }
  .st-grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-3); max-width: 560px; }
  @media (max-width: 640px) { .st-grid-2, .st-names > div { grid-template-columns: 1fr; } }
</style>
