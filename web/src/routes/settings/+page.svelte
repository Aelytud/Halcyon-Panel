<script lang="ts">
  import { untrack } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import {
    Badge,
    Button,
    ConfirmDialog,
    Combobox,
    Drawer,
    EmptyState,
    ErrorState,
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
    type TabItem,
    type TableColumn, Callout, Reveal, reveal
  } from '@aelytud/kronos-ui';
  import DomainHosts from '$lib/components/DomainHosts.svelte';
  import { api } from '$lib/api/client.js';
  import { isAdmin } from '$lib/state/session.svelte.js';
  import { principalOptions } from '$lib/principals.js';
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
    { value: 'quotas', label: 'Contingents' },
    { value: 'network', label: 'Domains & load balancers' }
  ];

  let users = $state<UserSummary[]>([]);
  let groups = $state<Group[]>([]);
  let quotas = $state<PrincipalQuotaRecord[]>([]);
  let domains = $state<DnsDomain[]>([]);
  let loadBalancers = $state<LoadBalancer[]>([]);
  let netSettings = $state<NetworkingSettings | null>(null);
  let dnsInfo = $state<DnsInfo | null>(null);
  /** Only the first load shows placeholders; later ones refresh the tables in place. */
  let adminLoading = $state(true);
  let failed = $state<Record<string, string | undefined>>({});

  // Port range form (explicit StickySaveBar)
  let netStart = $state(25500);
  let netEnd = $state(25999);
  let netHideIps = $state(true);
  let savingNet = $state(false);

  const netDirty = $derived(
    netSettings !== null &&
      (Number(netStart) !== netSettings.portRangeStart || Number(netEnd) !== netSettings.portRangeEnd)
  );

  /** One failing list must not empty the others, and says so instead of looking empty. */
  async function part<T>(key: string, load: Promise<T>, take: (value: T) => void): Promise<void> {
    try {
      take(await load);
      failed[key] = undefined;
    } catch (err) {
      failed[key] = errorMessage(err);
    }
  }

  async function loadAdminData(): Promise<void> {
    if (!isAdmin()) return;
    // The group list also picks up new groups from Authentik, so the contingents wait for it.
    const groupList = api.get<Group[]>('/rbac/synced-groups');
    await Promise.all([
      part('users', api.get<UserSummary[]>('/rbac/users'), (v) => (users = v)),
      part('groups', groupList, (v) => (groups = v)),
      part('quotas', groupList.catch(() => null).then(() => api.get<PrincipalQuotaRecord[]>('/admin/quotas')), (v) => (quotas = v)),
      part('domains', api.get<DnsDomain[]>('/admin/domains'), (v) => (domains = v)),
      part('lbs', api.get<LoadBalancer[]>('/admin/load-balancers'), (v) => (loadBalancers = v)),
      part('net', api.get<NetworkingSettings>('/admin/networking'), (v) => {
        // A port range somebody is typing stays; only untouched fields follow the server.
        const keep = netDirty;
        netSettings = v;
        netHideIps = v.hideInternalIps;
        if (!keep) discardNetworkingPorts();
      }),
      part('dns', api.get<DnsInfo>('/dns'), (v) => (dnsInfo = v))
    ]);
    adminLoading = false;
  }

  $effect(() => {
    if (isAdmin()) void untrack(loadAdminData);
  });

  const principals = $derived(principalOptions(users, groups));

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
      .map((q) => {
        const p = principals.find((x) => x.id === q.principalId);
        return { value: q.principalId, label: p?.label ?? q.principalName, hint: p?.hint, person: { kind: q.principalType, email: p?.email } };
      })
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

  /** An empty field means unlimited, so a typing error must not be read as an empty one. */
  const amount = (text: string): number | null => (text.trim() ? Number(text.trim().replace(',', '.')) : null);
  const parseOptNum = (text: string, mult: number): number | null => {
    const n = amount(text);
    return n === null ? null : Math.round(n * mult);
  };
  const amountProblem = (text: string, whole = false): string | undefined => {
    const n = amount(text);
    if (n === null) return undefined;
    if (!Number.isFinite(n) || n < 0) return 'Enter a number, or leave it empty.';
    return whole && !Number.isInteger(n) ? 'Enter a whole number.' : undefined;
  };
  const quotaProblem = $derived(!qDisabled && Boolean(amountProblem(qCpu) || amountProblem(qMem) || amountProblem(qStorage, true) || amountProblem(qMaxServers, true)));

  async function saveQuota(): Promise<void> {
    if (!qTarget || quotaProblem) return;
    savingQuota = true;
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
      pushToast({ title: `Contingent of ${qTarget.principalName} saved`, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save the contingent', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingQuota = false;
    }
  }

  const groupQuotas = $derived(quotas.filter((q) => q.principalType === 'group' && q.id));
  const userQuotas = $derived(quotas.filter((q) => q.principalType === 'user' && q.id));

  const cores = (m: number) => String(Math.round(m / 100) / 10);
  const gib = (mib: number) => String(Math.round((mib / 1024) * 10) / 10);
  /** "5.2 of 8 cores"; without a limit just what is used. */
  function useOf(used: string, limit: string | null, unit: string): string {
    return limit === null ? `${used} ${unit}` : `${used} of ${limit} ${unit}`;
  }
  const quotaColumns: TableColumn<PrincipalQuotaRecord>[] = [
    { key: 'principalName', label: 'Name', render: quotaNameCell },
    { key: 'cpu', label: 'CPU', text: (q) => useOf(cores(q.usage.cpuMillicores), q.quotaDisabled || q.cpuMillicores == null ? null : cores(q.cpuMillicores), 'cores') },
    { key: 'memory', label: 'Memory', text: (q) => useOf(gib(q.usage.memoryMib), q.quotaDisabled || q.memoryMib == null ? null : gib(q.memoryMib), 'GiB') },
    { key: 'disk', label: 'Disk', text: (q) => useOf(String(q.usage.storageGi), q.quotaDisabled || q.storageGi == null ? null : String(q.storageGi), 'GiB') },
    { key: 'servers', label: 'Servers', text: (q) => useOf(String(q.usage.serverCount), q.quotaDisabled || q.maxServers == null ? null : String(q.maxServers), '').trim() }
  ];

  const rangeProblem = (from: unknown, to: unknown): string | null =>
    Number(from) >= 1024 && Number(to) <= 65535 && Number(from) <= Number(to) ? null : 'The first port must be at least 1024 and not above the last one.';

  // --- Global Networking --------------------------------------------------------------
  async function saveNetworkingPorts(): Promise<void> {
    if (rangeProblem(netStart, netEnd)) return;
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
    lbInternalIp = lb?.internalIp ?? '';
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
      summary: 'May use this load balancer'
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
      pushToast({ title: 'Access saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save access', description: errorMessage(err), tone: 'danger' });
      throw err;
    }
  }

  async function removeLbGrant(grant: AccessGrantRow): Promise<void> {
    if (lbPermTarget) await removeGrant(`/admin/load-balancers/${lbPermTarget.id}/permissions/${grant.id}`);
  }

  async function removeGrant(path: string): Promise<void> {
    try {
      await api.delete(path);
      await loadAdminData();
      pushToast({ title: 'Access removed', tone: 'info' });
    } catch (err) {
      pushToast({ title: 'Could not remove access', description: errorMessage(err), tone: 'danger' });
      throw err;
    }
  }

  const lbColumns: TableColumn<LoadBalancer>[] = [
    { key: 'name', label: 'Load balancer', render: lbNameCell },
    { key: 'internalIp', label: 'Internal address', mono: true, text: (lb) => lb.internalIp ?? 'None' },
    { key: 'publicTarget', label: 'Public address', mono: true, text: (lb) => lb.publicTarget || 'Panel default' },
    { key: 'ports', label: 'Ports', text: (lb) => `${lb.portRangeStart} to ${lb.portRangeEnd}, ${lb.allocatedPorts} used` }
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
  let domReserved = $state<string[]>([]);
  let savingDom = $state(false);
  let cfZones = $state<{ id: string; name: string }[]>([]);
  let loadingZones = $state(false);
  let zonesProblem = $state<string | null>(null);
  let domSub = $state('');
  const OTHER = 'other';
  let domPick = $state('');
  const pickedZone = $derived(cfZones.find((z) => z.id === domPick) ?? null);
  const domSubClean = $derived(domSub.trim().toLowerCase().replace(/^\.+|\.+$/g, ''));
  /** The domain that is saved: a name under a picked zone, the zone itself, or what was typed. */
  const domFull = $derived(
    !domEditId && pickedZone
      ? (domSubClean ? `${domSubClean}.${pickedZone.name}` : pickedZone.name)
      : domZone.trim().toLowerCase().replace(/\.$/, '')
  );
  const domProblem = $derived.by(() => {
    // Once it is saved, the new domain is in the list itself.
    if (domEditId || !domFull || savingDom) return undefined;
    if (!domFull.split('.').every((l) => /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(l))) return 'Use letters, digits, hyphens and dots.';
    return isAdded(domFull) ? `${domFull} is already added.` : undefined;
  });
  const isAdded = (zone: string): boolean => domains.some((d) => d.zone === zone);
  /** Why a zone cannot be picked any more: it is added itself, or a name under it is. */
  function takenBy(zone: string): string | undefined {
    if (isAdded(zone)) return 'Already added';
    const below = domains.filter((d) => d.zone.endsWith(`.${zone}`));
    return below.length ? `${below.map((d) => d.zone).join(', ')} added` : undefined;
  }
  let deleteDomTarget = $state<DnsDomain | null>(null);

  function openDomDrawer(d: DnsDomain | null): void {
    domEditId = d?.id ?? null;
    domZone = d?.zone ?? '';
    domSub = '';
    domPick = '';
    domCfId = d?.cloudflareZoneId ?? '';
    domDefault = d?.isDefault ?? domains.length === 0;
    domApex = d?.allowApex ?? false;
    domAllUsers = d?.allowAllUsers ?? false;
    domPublic = d?.publicEnabled ?? true;
    domReserved = [...(d?.reservedNames ?? [])];
    domDrawer = true;
    if (!d && netSettings?.cloudflareEnabled) void loadZones();
  }

  async function saveDomain(): Promise<void> {
    if (!domFull || domProblem) return;
    savingDom = true;
    try {
      const payload = {
        ...(domEditId ? {} : { zone: domFull }),
        cloudflareZoneId: (domEditId ? domCfId.trim() : pickedZone?.id) || undefined,
        isDefault: domDefault,
        allowApex: domApex,
        allowAllUsers: domAllUsers,
        publicEnabled: domPublic,
        reservedNames: domReserved
      };
      if (domEditId) await api.patch(`/admin/domains/${domEditId}`, payload);
      else await api.post('/admin/domains', payload);
      domDrawer = false;
      await loadAdminData();
      pushToast({ title: 'Domain saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save domain', description: errorMessage(err), tone: 'danger' });
    } finally {
      savingDom = false;
    }
  }

  /** The domains of the connected Cloudflare account, to pick from. */
  async function loadZones(): Promise<void> {
    loadingZones = true;
    zonesProblem = null;
    try {
      cfZones = await api.get<{ id: string; name: string }[]>('/admin/cloudflare/zones');
      domPick = cfZones.find((z) => !takenBy(z.name))?.id ?? OTHER;
    } catch (err) {
      cfZones = [];
      domPick = OTHER;
      zonesProblem = errorMessage(err);
    } finally {
      loadingZones = false;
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
      summary: p.allowApex ? 'Subdomains and apex' : 'Subdomains',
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
      pushToast({ title: 'Access saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save access', description: errorMessage(err), tone: 'danger' });
      throw err;
    }
  }

  async function removeDomGrant(grant: AccessGrantRow): Promise<void> {
    if (domPermTarget) await removeGrant(`/admin/domains/${domPermTarget.id}/permissions/${grant.id}`);
  }

  const domainColumns: TableColumn<DnsDomain>[] = [
    { key: 'zone', label: 'Domain', render: domZoneCell },
    { key: 'scope', label: 'DNS', text: (d) => (d.publicEnabled ? 'Public and internal' : 'Internal only') },
    { key: 'access', label: 'Access', text: (d) => (d.allowAllUsers ? 'Everyone' : d.permissions.length ? d.permissions.map((p) => p.principalName).join(', ') : 'Only administrators') }
  ];
</script>

{#snippet notLoaded(title: string, reason: string | undefined)}
  <ErrorState {title} description={reason} onretry={() => void loadAdminData()} />
{/snippet}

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
    {#if !lb.enabled}<Badge>Off</Badge>{/if}
  </div>
{/snippet}

{#snippet domZoneCell(d: DnsDomain)}
  <div class="st-cell">
    <span class="st-hosts">
      <strong class="u-mono">*.{d.zone}</strong>
      {#if d.allowApex}<strong class="u-mono">{d.zone}</strong>{/if}
      {#if d.reservedNames.length}<span class="u-muted">Except <span class="u-mono">{d.reservedNames.slice(0, 3).join(', ')}</span>{d.reservedNames.length > 3 ? ` and ${d.reservedNames.length - 3} more` : ''}</span>{/if}
      {#if d.directoryGroup}<span class="u-muted">{d.directoryGroup}</span>{/if}
    </span>
    {#if d.isDefault}<Badge>Default</Badge>{/if}
  </div>
{/snippet}

<PageLayout variant="settings">
  {#snippet header()}
    <PageHeader
      breadcrumbs={[{ label: 'System' }]}
      title="Settings"
      description="How much people may use, and how their servers are reached."
    />
  {/snippet}

  {#if !isAdmin()}
    <EmptyState title="Only for administrators" description="Ask an administrator if you need a bigger contingent or another domain." />
  {:else}
    <Tabs items={tabs} value={tab} onchange={setTab} />

    <div class="st-sections">
    {#if tab === 'quotas'}
      <p class="st-lede is-intro">A contingent limits how much the servers of a person or group may use. CPU and memory count while a server runs, disk always counts. Servers an administrator takes out never count.</p>

      <Section title="Groups">
        {#snippet aside()}<Button size="sm" icon="plus" onclick={() => openAddQuota('group')}>Add group</Button>{/snippet}
        <p class="st-lede">What the servers owned by a group may use together.</p>
        {#if failed.quotas && !quotas.length}
          {@render notLoaded('The contingents could not be loaded', failed.quotas)}
        {:else}
          <Table columns={quotaColumns} rows={groupQuotas} loading={adminLoading} skeletonRows={2} rowKey={(q) => q.principalId}>
            {#snippet rowActions(q)}
              <Button size="sm" variant="ghost" onclick={() => openQuotaDrawer(q)}>Edit</Button>
              <Button size="sm" variant="ghost" onclick={() => (qRemove = q)}>Remove</Button>
            {/snippet}
            {#snippet empty()}<EmptyState title="No limits for groups" description="Groups without a contingent are unlimited." />{/snippet}
          </Table>
        {/if}
      </Section>

      <Section title="People">
        {#snippet aside()}<Button size="sm" icon="plus" onclick={() => openAddQuota('user')}>Add user</Button>{/snippet}
        <p class="st-lede">A contingent of their own replaces the ones of their groups.</p>
        {#if failed.quotas && !quotas.length}
          {@render notLoaded('The contingents could not be loaded', failed.quotas)}
        {:else}
          <Table columns={quotaColumns} rows={userQuotas} loading={adminLoading} skeletonRows={2} rowKey={(q) => q.principalId}>
            {#snippet rowActions(q)}
              <Button size="sm" variant="ghost" onclick={() => openQuotaDrawer(q)}>Edit</Button>
              <Button size="sm" variant="ghost" onclick={() => (qRemove = q)}>Remove</Button>
            {/snippet}
            {#snippet empty()}<EmptyState title="No limits for people" description="Without their own contingent, people get the highest one of their groups." />{/snippet}
          </Table>
        {/if}
      </Section>
    {:else}
      <Section title="Domains">
        {#snippet aside()}
          <div class="st-cell">
            <Button size="sm" icon="plus" onclick={() => openDomDrawer(null)}>Add domain</Button>
          </div>
        {/snippet}
        <p class="st-lede">A server can have a name like survival.example.com instead of an address and port.</p>
        {#if failed.domains && !domains.length}
          {@render notLoaded('The domains could not be loaded', failed.domains)}
        {:else}
          <Table columns={domainColumns} rows={domains} loading={adminLoading} skeletonRows={2} rowKey={(d) => d.id}>
            {#snippet rowActions(d)}
              <Button size="sm" variant="ghost" onclick={() => (domPermTargetId = d.id)}>Access</Button>
              <Button size="sm" variant="ghost" onclick={() => openDomDrawer(d)}>Edit</Button>
              <Button size="sm" variant="ghost" onclick={() => (deleteDomTarget = d)}>Delete</Button>
            {/snippet}
            {#snippet empty()}
              <EmptyState title="No domains yet" description="Without one, players connect with address and port." />
            {/snippet}
          </Table>
        {/if}
        {#if dnsInfo?.enabled}
          <dl class="st-names">
            <div>
              <dt>At home</dt>
              <dd>
                {#if netSettings?.unifiEnabled}Halcyon enters the names in the UniFi gateway.
                {:else if dnsInfo.internal}Halcyon marks them in the cluster and ExternalDNS enters them in the home network's DNS.
                {:else}Not published. Players at home connect with address and port.{/if}
              </dd>
            </div>
            <div>
              <dt>On the internet</dt>
              <dd>
                {#if netSettings?.cloudflareEnabled}Halcyon enters the names at Cloudflare.
                {:else if dnsInfo.public}Halcyon marks them in the cluster and ExternalDNS enters them in public DNS.
                {:else}Not published. Friends outside connect with your public address and the server's port.{/if}
              </dd>
            </div>
          </dl>
        {/if}
      </Section>

      <Section title="Load balancers">
        {#snippet aside()}<Button size="sm" icon="plus" onclick={() => openLbDrawer(null)}>Add load balancer</Button>{/snippet}
        <p class="st-lede">The way into the cluster: an internal address with a range of ports that your router or a proxy forwards to.</p>
        {#if failed.lbs && !loadBalancers.length}
          {@render notLoaded('The load balancers could not be loaded', failed.lbs)}
        {:else}
          <Table columns={lbColumns} rows={loadBalancers} loading={adminLoading} skeletonRows={2} rowKey={(lb) => lb.id}>
            {#snippet rowActions(lb)}
              <Button size="sm" variant="ghost" onclick={() => (lbPermTargetId = lb.id)}>Access</Button>
              <Button size="sm" variant="ghost" onclick={() => openLbDrawer(lb)}>Edit</Button>
              <Button size="sm" variant="ghost" onclick={() => (deleteLbTarget = lb)}>Delete</Button>
            {/snippet}
            {#snippet empty()}
              <EmptyState title="No load balancers yet" description="Add one to give servers fixed ports that a router can forward." />
            {/snippet}
          </Table>
        {/if}
      </Section>

      <Section title="Default ports">
        <p class="st-lede">New servers get a free port from this range unless their load balancer has its own.</p>
        <div class="st-grid-2">
          <NumberInput bind:value={netStart} label="First port" min={1024} max={65535} />
          <NumberInput bind:value={netEnd} label="Last port" min={1024} max={65535} />
        </div>
        {#if rangeProblem(netStart, netEnd)}<p class="st-problem" role="alert" transition:reveal>{rangeProblem(netStart, netEnd)}</p>{/if}
      </Section>

      <Section title="Privacy">
        <div>
          <SettingRow
            title="Hide internal addresses"
            description="Players only see names and ports. Administrators still see everything."
          >
            <Switch label="Hide internal addresses" hideLabel checked={netHideIps} disabled={!netSettings} onchange={(v) => void toggleHideIps(v)} />
          </SettingRow>
        </div>
      </Section>
    {/if}
    </div>
  {/if}

  {#snippet footer()}
    {#if tab === 'network'}
      <StickySaveBar
        dirty={netDirty}
        saving={savingNet}
        summary="The default ports are not saved yet"
        error={rangeProblem(netStart, netEnd)}
        onsave={() => void saveNetworkingPorts()}
        ondiscard={discardNetworkingPorts}
      />
    {/if}
  {/snippet}
</PageLayout>

<Drawer open={quotaDrawer} size="md" title={qAdd ? `Contingent for a ${qAdd === 'group' ? 'group' : 'person'}` : `Contingent for ${qTarget?.principalName ?? ''}`} description="An empty field means unlimited." onclose={() => (quotaDrawer = false)}>
  <div class="st-stack">
    {#if qAdd}
      <Combobox
        label={qAdd === 'group' ? 'Group' : 'Person'}
        value={qTarget?.principalId ?? null}
        placeholder={qAdd === 'group' ? 'Search groups' : 'Search people'}
        options={qAddOptions}
        onchange={(v) => (qTarget = quotas.find((q) => q.principalId === v && q.principalType === qAdd) ?? null)}
      />
    {/if}
    <Switch
      label="Unlimited"
      description="No limits at all, also not the ones of their groups."
      checked={qDisabled}
      onchange={(v) => (qDisabled = v)}
    />
    <Input bind:value={qCpu} label="CPU of running servers (cores)" placeholder="Unlimited" inputmode="decimal" disabled={qDisabled} error={qDisabled ? undefined : amountProblem(qCpu)} />
    <Input bind:value={qMem} label="Memory of running servers (GiB)" placeholder="Unlimited" inputmode="decimal" disabled={qDisabled} error={qDisabled ? undefined : amountProblem(qMem)} />
    <Input bind:value={qStorage} label="Disk of all servers (GiB)" placeholder="Unlimited" inputmode="numeric" disabled={qDisabled} error={qDisabled ? undefined : amountProblem(qStorage, true)} />
    <Input bind:value={qMaxServers} label="Number of servers" placeholder="Unlimited" inputmode="numeric" disabled={qDisabled} error={qDisabled ? undefined : amountProblem(qMaxServers, true)} />
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (quotaDrawer = false)}>Cancel</Button>
    <Button variant="primary" loading={savingQuota} disabled={!qTarget || quotaProblem} onclick={() => void saveQuota()}>Save contingent</Button>
  {/snippet}
</Drawer>

<Drawer open={lbDrawer} size="md" title={lbEditId ? 'Edit load balancer' : 'Add load balancer'} description="An internal address and the ports that lead to it from outside." onclose={() => (lbDrawer = false)}>
  <div class="st-stack">
    <Input bind:value={lbName} label="Name" placeholder="Home router" />
    {#if !lbEditId}<Input bind:value={lbSlug} label="Short name" optional placeholder="home" mono />{/if}
    <Input bind:value={lbInternalIp} label="Internal address" placeholder="10.0.0.200" mono />
    <Input bind:value={lbPublicTarget} label="Public address or host name" optional placeholder="play.example.com or 203.0.113.10" mono />
    <div class="st-grid-2">
      <NumberInput bind:value={lbStart} label="First port" min={1024} max={65535} />
      <NumberInput bind:value={lbEnd} label="Last port" min={1024} max={65535} />
    </div>
    {#if rangeProblem(lbStart, lbEnd)}<p class="st-problem" role="alert" transition:reveal>{rangeProblem(lbStart, lbEnd)}</p>{/if}
    <Switch label="Default" description="New servers use it unless somebody picks another." checked={lbDefault} onchange={(v) => (lbDefault = v)} />
    <Switch label="Everyone may use it" description="Otherwise only the people and groups under Access." checked={lbAllUsers} onchange={(v) => (lbAllUsers = v)} />
    <Switch label="On" description="Off keeps it saved, but no server can pick it." checked={lbEnabled} onchange={(v) => (lbEnabled = v)} />
    <Input bind:value={lbNotes} label="Notes" optional placeholder="Forwarded on the router since spring" />
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (lbDrawer = false)}>Cancel</Button>
    <Button variant="primary" loading={savingLb} disabled={!lbName.trim() || !lbInternalIp.trim() || Boolean(rangeProblem(lbStart, lbEnd))} onclick={() => void saveLb()}>Save load balancer</Button>
  {/snippet}
</Drawer>

<Drawer open={lbPermTarget !== null} size="lg" title={lbPermTarget ? `Access to ${lbPermTarget.name}` : 'Access'} description="Who may pick this load balancer for a server." onclose={() => (lbPermTargetId = null)}>
  {#if lbPermTarget}
    <ResourceAccess
      title="Load balancer access"
      callout={lbPermTarget.allowAllUsers ? 'Everyone may use this load balancer. Turn that off under Edit, then this list counts.' : undefined}
      calloutWord="Open to everyone"
      grants={lbPermGrants}
      {principals}
      onsave={saveLbGrant}
      onremove={removeLbGrant}
    />
  {/if}
</Drawer>

<Drawer open={domDrawer} size="md" title={domEditId ? `Edit ${domZone}` : 'Add domain'} description="Zone for the hostnames of game servers." onclose={() => (domDrawer = false)}>
  <div class="st-stack">
    {#if !domEditId && netSettings?.cloudflareEnabled}
      <Select label="Domain" value={domPick} disabled={loadingZones}
        placeholder={loadingZones ? 'Reading from Cloudflare' : 'Choose a domain'}
        options={[...cfZones.map((z) => ({ value: z.id, label: z.name, disabled: Boolean(takenBy(z.name)), hint: takenBy(z.name) })), { value: OTHER, label: 'Another domain' }]}
        onchange={(v) => (domPick = v)} />
      <Reveal when={zonesProblem}>
        <Callout tone="danger" word="Cloudflare did not answer">{zonesProblem} <button type="button" class="u-link-btn" onclick={() => void loadZones()}>Try again</button></Callout>
      </Reveal>
      <Reveal when={pickedZone}>
        <Input bind:value={domSub} label="Subdomain" optional placeholder="play" suffix={`.${pickedZone?.name ?? ''}`} mono autocomplete="off" spellcheck={false}
          error={domProblem} />
      </Reveal>
    {/if}
    <Reveal when={domEditId || !netSettings?.cloudflareEnabled || domPick === OTHER}>
      <Input bind:value={domZone} label={!domEditId && netSettings?.cloudflareEnabled ? 'Zone' : 'Domain'} placeholder="play.example.com" mono disabled={Boolean(domEditId)} error={domProblem} />
    </Reveal>
    {#if domEditId}
      <Input bind:value={domCfId} label="Cloudflare zone ID" optional placeholder="Found automatically" mono />
    {/if}
    <Reveal when={domFull && !domProblem}>
      <DomainHosts zone={domFull} bind:apex={domApex} bind:reserved={domReserved} />
    </Reveal>
    <Switch label="Default domain" description="Preselected for new servers." checked={domDefault} onchange={(v) => (domDefault = v)} />
    <Switch label="Allow all users" description="When off, only users and groups listed under Access." checked={domAllUsers} onchange={(v) => (domAllUsers = v)} />
    <Switch label="Public DNS" description="Records at Cloudflare, for servers reachable from the internet. Names always work in the home network." checked={domPublic} onchange={(v) => (domPublic = v)} />
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (domDrawer = false)}>Cancel</Button>
    <Button variant="primary" loading={savingDom} disabled={!domFull || Boolean(domProblem) || loadingZones} onclick={() => void saveDomain()}>Save domain</Button>
  {/snippet}
</Drawer>

<Drawer open={domPermTarget !== null} size="lg" title={domPermTarget ? `Access to ${domPermTarget.zone}` : 'Access'} description="Who may give servers a name under this domain." onclose={() => (domPermTargetId = null)}>
  {#if domPermTarget}
    <ResourceAccess
      title="Domain access"
      callout={domPermTarget.allowAllUsers ? 'Everyone may use this domain. Turn that off under Edit, then this list counts.' : undefined}
      calloutWord="Open to everyone"
      grants={domPermGrants}
      {principals}
      extraFlags={domPermTarget.allowApex ? [{ key: 'allowApex', label: `May also use the apex (${domPermTarget.zone})` }] : []}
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
  description="Servers that use it can no longer be reached from outside."
  confirmLabel="Delete"
  onclose={() => (deleteLbTarget = null)}
  onconfirm={() => void confirmRemoveLb()}
/>

<ConfirmDialog
  open={deleteDomTarget !== null}
  tone="danger"
  title={`Delete domain ${deleteDomTarget?.zone ?? ''}?`}
  description="Nobody can pick it for a server any more."
  confirmLabel="Delete"
  onclose={() => (deleteDomTarget = null)}
  onconfirm={() => void confirmRemoveDom()}
/>

<style>
  .st-hosts { display: flex; flex-direction: column; min-width: 0; }
  .st-cell { display: flex; align-items: center; gap: var(--space-2); flex-wrap: wrap; }
  .st-sections { display: flex; flex-direction: column; gap: var(--space-8); padding-top: var(--space-2); }
  .st-stack { display: flex; flex-direction: column; gap: var(--space-4); }
  .st-lede.is-intro { margin: 0 0 calc(-1 * var(--space-4)); max-width: 75ch; }
  .st-problem { margin: 0; font-size: 13px; line-height: 18px; color: var(--danger); }
  .st-lede { margin: calc(-1 * var(--space-2)) 0 0; font-size: 14px; line-height: 20px; color: var(--ink-muted); }
  .st-names { margin: 0; font-size: 14px; line-height: 20px; }
  .st-names > div { display: grid; grid-template-columns: 160px minmax(0, 1fr); gap: var(--space-1) var(--space-4); padding: var(--space-1) 0; }
  .st-names dt { font-weight: 500; }
  .st-names dd { margin: 0; color: var(--ink-muted); }
  .st-grid-2 { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-3); max-width: 560px; }
  @media (max-width: 640px) { .st-grid-2, .st-names > div { grid-template-columns: 1fr; } }
</style>
