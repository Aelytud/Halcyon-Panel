<script lang="ts">
  import {
    Button,
    Callout,
    Checkbox,
    ConfirmDialog,
    Input,
    PageHeader,
    Select,
    ThemePicker,
    pushToast
  } from '@aelytud/kronos-ui';
  import { apiFetch } from '$lib/api/halcyon.js';
  import type { AuthentikRoleMapping, Group, Role } from '$lib/types/halcyon.js';

  let activeTab = $state('mappings');
  let mappings = $state<AuthentikRoleMapping[]>([]);
  let roles = $state<Role[]>([]);
  let groups = $state<Group[]>([]);
  let allPermissions = $state<string[]>([]);
  let error = $state<string | null>(null);
  let removeMappingTarget = $state<AuthentikRoleMapping | null>(null);

  let newMappingGroup = $state('');
  let newMappingRoleId = $state('');

  let newRoleName = $state('');
  let newRoleDescription = $state('');
  let newRolePermissions = $state<string[]>([]);

  const roleOptions = $derived(roles.map((r) => ({ value: r.id, label: r.name })));

  async function loadAll(): Promise<void> {
    error = null;
    const [mRes, rRes, gRes, pRes] = await Promise.allSettled([
      apiFetch<AuthentikRoleMapping[]>('/api/v1/rbac/mappings'),
      apiFetch<Role[]>('/api/v1/rbac/roles'),
      apiFetch<Group[]>('/api/v1/rbac/groups'),
      apiFetch<string[]>('/api/v1/rbac/permissions')
    ]);
    if (mRes.status === 'fulfilled') mappings = mRes.value;
    if (rRes.status === 'fulfilled') {
      roles = rRes.value;
      if (!newMappingRoleId && rRes.value[0]) {
        newMappingRoleId = rRes.value[0].id;
      }
    } else {
      error =
        rRes.reason instanceof Error
          ? rRes.reason.message
          : 'Admin RBAC permission required to manage roles';
    }
    if (gRes.status === 'fulfilled') groups = gRes.value;
    if (pRes.status === 'fulfilled') allPermissions = pRes.value;
  }

  $effect(() => {
    void loadAll();
  });

  async function addMapping(ev: Event): Promise<void> {
    ev.preventDefault();
    if (!newMappingGroup.trim() || !newMappingRoleId) return;
    try {
      await apiFetch('/api/v1/rbac/mappings', {
        method: 'POST',
        body: JSON.stringify({
          authentik_group_name: newMappingGroup,
          role_id: newMappingRoleId
        })
      });
      newMappingGroup = '';
      await loadAll();
      pushToast({ title: 'Group mapping added', tone: 'success' });
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed creating mapping';
    }
  }

  async function confirmDeleteMapping(): Promise<void> {
    if (!removeMappingTarget) return;
    try {
      await apiFetch(`/api/v1/rbac/mappings/${removeMappingTarget.id}`, { method: 'DELETE' });
      removeMappingTarget = null;
      await loadAll();
      pushToast({ title: 'Mapping removed', tone: 'info' });
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed removing mapping';
      removeMappingTarget = null;
    }
  }

  async function createRole(ev: Event): Promise<void> {
    ev.preventDefault();
    if (!newRoleName.trim()) return;
    try {
      await apiFetch('/api/v1/rbac/roles', {
        method: 'POST',
        body: JSON.stringify({
          name: newRoleName,
          description: newRoleDescription,
          permissions: newRolePermissions
        })
      });
      newRoleName = '';
      newRoleDescription = '';
      newRolePermissions = [];
      await loadAll();
      pushToast({ title: 'Role saved', tone: 'success' });
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed saving role';
    }
  }

  function setPerm(perm: string, checked: boolean): void {
    if (checked) {
      if (!newRolePermissions.includes(perm)) {
        newRolePermissions = [...newRolePermissions, perm];
      }
    } else {
      newRolePermissions = newRolePermissions.filter((p) => p !== perm);
    }
  }
</script>

<div class="u-main-col">
  <PageHeader
    breadcrumbs={[{ label: 'System' }]}
    title="Access, RBAC & Appearance"
    description="Synchronize Authentik groups to Halcyon roles, inspect permissions, and select your theme."
    meta={[
      { value: mappings.length, label: 'mappings' },
      { value: roles.length, label: 'roles' },
      { value: groups.length, label: 'groups' }
    ]}
    tabs={[
      { value: 'mappings', label: 'Group mappings', count: mappings.length },
      { value: 'roles', label: 'Roles', count: roles.length },
      { value: 'groups', label: 'Synced groups', count: groups.length },
      { value: 'appearance', label: 'Appearance' }
    ]}
    {activeTab}
    ontabchange={(tab) => {
      activeTab = tab;
    }}
  />

  <div class="u-main-body">
    {#if error && activeTab !== 'appearance'}
      <Callout tone="warning" word="Notice">{error}</Callout>
    {/if}

    {#if activeTab === 'mappings'}
      <section class="u-section">
        <form
          class="u-toolbar"
          style="max-width: 680px; align-items: flex-end"
          onsubmit={addMapping}
        >
          <div style="flex: 1">
            <Input
              bind:value={newMappingGroup}
              label="Authentik group"
              placeholder="friends-mc"
              mono
            />
          </div>
          <div style="width: 190px">
            <Select bind:value={newMappingRoleId} label="Role" options={roleOptions} />
          </div>
          <Button type="submit" variant="primary" size="sm">Map group</Button>
        </form>

        <div class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Authentik Group</th>
                <th>Halcyon Role</th>
                <th class="is-num">Action</th>
              </tr>
            </thead>
            <tbody>
              {#each mappings as m (m.id)}
                <tr>
                  <td class="is-mono">{m.authentik_group_name}</td>
                  <td><span class="u-name">{m.role_name || m.role_id}</span></td>
                  <td class="is-num">
                    <Button size="sm" variant="danger" onclick={() => (removeMappingTarget = m)}>
                      Remove
                    </Button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </section>
    {:else if activeTab === 'roles'}
      <section class="u-section">
        <form class="a-form-stack" onsubmit={createRole}>
          <div class="a-grid-2">
            <Input bind:value={newRoleName} label="Role name" placeholder="operator" />
            <Input
              bind:value={newRoleDescription}
              label="Description"
              placeholder="Optional description"
            />
          </div>

          <div class="a-perm-grid">
            {#each allPermissions as perm (perm)}
              <Checkbox
                checked={newRolePermissions.includes(perm)}
                label={perm}
                onchange={(checked) => setPerm(perm, checked)}
              />
            {/each}
          </div>

          <div>
            <Button type="submit" variant="primary" size="sm">Save role</Button>
          </div>
        </form>

        <div class="u-table-wrap">
          <table class="u-table">
            <thead>
              <tr>
                <th>Role</th>
                <th>Description</th>
                <th>Permissions</th>
              </tr>
            </thead>
            <tbody>
              {#each roles as r (r.id)}
                <tr>
                  <td><span class="u-name">{r.name}</span></td>
                  <td class="u-muted">{r.description || '–'}</td>
                  <td class="is-mono" style="white-space: normal">{r.permissions.join(', ')}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </section>
    {:else if activeTab === 'groups'}
      <section class="u-table-wrap">
        <table class="u-table">
          <thead>
            <tr>
              <th>Authentik Group Name</th>
              <th>Display Name</th>
              <th>Last Synced</th>
            </tr>
          </thead>
          <tbody>
            {#if groups.length === 0}
              <tr>
                <td colspan="3" class="u-table-empty">No Authentik groups synced yet.</td>
              </tr>
            {:else}
              {#each groups as g (g.id)}
                <tr>
                  <td class="is-mono">{g.authentik_group_name}</td>
                  <td>{g.display_name}</td>
                  <td class="is-mono u-muted">{g.synced_at}</td>
                </tr>
              {/each}
            {/if}
          </tbody>
        </table>
      </section>
    {:else}
      <section class="u-section" style="max-width: 640px">
        <h2 class="u-section-title">Kronos Theme</h2>
        <p class="u-page-desc">Six Kronos themes stored locally across all views.</p>
        <ThemePicker />
      </section>
    {/if}
  </div>

  <ConfirmDialog
    open={Boolean(removeMappingTarget)}
    title="Remove role mapping?"
    description={`Group ${removeMappingTarget?.authentik_group_name || ''} will lose its mapped Halcyon role.`}
    confirmLabel="Remove"
    tone="danger"
    onclose={() => (removeMappingTarget = null)}
    onconfirm={confirmDeleteMapping}
  />
</div>
