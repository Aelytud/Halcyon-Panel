<script lang="ts">
  /*
   * The server's name at the top of the Network tab: what players type, big and copyable, and
   * underneath the records external-dns publishes, inside the network and on the internet.
   */
  import { Button, Callout, CopyValue, errorMessage, pushToast } from '@aelytud/kronos-ui';
  import { tick } from 'svelte';
  import { api } from '$lib/api/client.js';
  import type { DnsInfo, DnsRecord, Server } from '$lib/types/halcyon.js';
  import DnsNameField from './DnsNameField.svelte';

  interface Props {
    server: Server;
    info: DnsInfo;
    canEdit: boolean;
    onsaved: (s: Server) => void;
  }
  let { server, info, canEdit, onsaved }: Props = $props();

  let editing = $state(false);
  let name = $state('');
  let isPublic = $state(false);
  let valid = $state(true);
  let saving = $state(false);

  const game = $derived(server.ports.find((p) => p.name === server.dnsSrvPort) ?? server.ports.find((p) => p.exposure === 'loadbalancer'));

  function edit(): void {
    name = server.dnsName ?? '';
    isPublic = server.dnsPublic ?? false;
    editing = true;
    // Straight into the field, so typing never hits page shortcuts.
    void tick().then(() => (document.querySelector('.sa-edit input') as HTMLInputElement | null)?.focus());
  }
  async function save(): Promise<void> {
    if (!valid) return;
    saving = true;
    try {
      const s = await api.patch<Server>(`/servers/${server.id}`, { dnsName: name.trim().toLowerCase(), dnsPublic: isPublic });
      onsaved(s);
      editing = false;
      pushToast({ title: s.dnsName ? `${s.dns?.hostname ?? s.dnsName} saved` : 'Name removed', description: s.dnsName ? 'external-dns publishes it within a minute or two.' : undefined, tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save the address', description: errorMessage(err), tone: 'danger' });
    } finally {
      saving = false;
    }
  }

  const scopes = $derived.by(() => {
    const recs = server.dns?.records ?? [];
    return (['internal', 'public'] as const)
      .map((scope) => ({ scope, records: recs.filter((r) => r.scope === scope) }))
      .filter((g) => g.records.length);
  });
  const SCOPE = { internal: { title: 'Home network', note: 'Internal DNS, points at the LoadBalancer IP' }, public: { title: 'Internet', note: 'Cloudflare, DNS only' } };
  const show = (r: DnsRecord) => r.name.replace(`.${info.zone}`, '');
</script>

<section class="sa" aria-labelledby="sa-title">
  <header class="sa-head">
    <div class="sa-lead">
      <h2 id="sa-title">Address</h2>
      {#if server.dns && !editing}
        <div class="sa-addr"><CopyValue value={server.dns.address} /></div>
      {:else if !editing}
        <p class="sa-none">No name yet. Players join with the IP address{game?.externalIp ? ` ${game.externalIp}:${game.externalPort || game.port}` : ''}.</p>
      {/if}
    </div>
    {#if canEdit && !editing}
      <Button size="sm" variant="secondary" onclick={edit}>{server.dnsName ? 'Change' : 'Add a name'}</Button>
    {/if}
  </header>

  {#if editing}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="sa-edit" onkeydown={(e) => { if (e.key === 'Escape') editing = false; else if (e.key === 'Enter' && valid) void save(); }}>
      <DnsNameField {info} bind:name bind:isPublic bind:valid except={server.id} srv={!!server.dnsSrvService} port={game?.port ?? null} />
      <div class="sa-actions">
        <Button size="sm" variant="ghost" onclick={() => (editing = false)}>Cancel</Button>
        <Button size="sm" variant="primary" disabled={!valid} loading={saving} onclick={() => void save()}>{name.trim() ? 'Save' : 'Remove name'}</Button>
      </div>
    </div>
  {:else if server.dns}
    {#if server.dns.problem}<Callout tone="warning" word="Not published">{server.dns.problem}</Callout>{/if}
    <div class="sa-scopes">
      {#each scopes as g (g.scope)}
        <div class="sa-scope">
          <div class="sa-scope-head"><strong>{SCOPE[g.scope].title}</strong><span>{SCOPE[g.scope].note}</span></div>
          <dl class="sa-recs">
            {#each g.records as r (r.kind + r.name)}
              <div class="sa-rec">
                <dt><span class="sa-kind">{r.kind}</span><span class="u-mono">{show(r)}</span></dt>
                <dd class="u-mono">{#if r.value}{r.value}{:else}<span class="sa-wait">Waiting for an IP</span>{/if}</dd>
              </div>
            {/each}
          </dl>
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .sa { display: flex; flex-direction: column; gap: var(--space-4); padding: 20px; border-radius: var(--radius-lg); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line); }
  .sa-head { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--space-4); }
  .sa-lead { display: flex; flex-direction: column; gap: var(--space-2); min-width: 0; }
  .sa-lead h2 { margin: 0; font-size: 14px; line-height: 20px; font-weight: 500; color: var(--ink-muted); }
  .sa-addr { font-size: 18px; }
  .sa-none { margin: 0; font-size: 14px; line-height: 20px; color: var(--ink-muted); }
  .sa-edit { display: flex; flex-direction: column; gap: var(--space-3); max-width: 560px; }
  .sa-actions { display: flex; justify-content: flex-end; gap: var(--space-2); }
  .sa-scopes { display: grid; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: var(--space-3); }
  .sa-scope { display: flex; flex-direction: column; gap: var(--space-2); padding: var(--space-3) var(--space-4); border-radius: var(--radius-md); background: var(--bg-000); box-shadow: inset 0 0 0 1px var(--line); }
  .sa-scope-head { display: flex; align-items: baseline; justify-content: space-between; gap: var(--space-3); font-size: 13px; line-height: 20px; }
  .sa-scope-head strong { font-weight: 500; }
  .sa-scope-head span { color: var(--ink-muted); }
  .sa-recs { display: flex; flex-direction: column; margin: 0; }
  .sa-rec { display: flex; justify-content: space-between; gap: var(--space-3); padding: 6px 0; font-size: 13px; line-height: 20px; border-top: 1px solid var(--line); }
  .sa-rec dt { display: flex; align-items: center; gap: var(--space-2); min-width: 0; }
  .sa-rec dt .u-mono { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sa-rec dd { margin: 0; color: var(--ink-muted); white-space: nowrap; }
  .sa-kind { flex: none; width: 48px; font-size: 12px; font-weight: 500; color: var(--ink-muted); }
  .sa-wait { color: var(--warning); }
</style>
