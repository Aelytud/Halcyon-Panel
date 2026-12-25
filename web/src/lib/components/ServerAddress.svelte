<script lang="ts">
  /*
   * Server join address in the Network tab: copyable FQDN[:port] (no raw internal IPs),
   * editable domain/subdomain picker, and Cloudflare + UniFi DNS record overview.
   */
  import { Button, Callout, CopyValue, errorMessage, pushToast, Reveal, Swap } from '@aelytud/kronos-ui';
  import { tick } from 'svelte';
  import { api } from '$lib/api/client.js';
  import { gamePort, primaryAddress, type DnsInfo, type Server } from '$lib/types/halcyon.js';
  import DnsNameField from './DnsNameField.svelte';

  interface Props {
    server: Server;
    info: DnsInfo;
    canEdit: boolean;
    onsaved: (s: Server) => void;
  }
  let { server, info, canEdit, onsaved }: Props = $props();

  let editing = $state(false);
  let domainId = $state('');
  let name = $state('');
  let isPublic = $state(false);
  let valid = $state(true);
  let saving = $state(false);

  const game = $derived(gamePort(server));
  const address = $derived(primaryAddress(server));
  const fixedPort = $derived(game ? (game.allocatedPort ?? game.externalPort ?? game.port) : null);

  function edit(): void {
    domainId = server.dnsDomainId ?? info.defaultDomainId ?? info.domains?.[0]?.id ?? '';
    name = server.dnsName ?? '';
    isPublic = server.dnsPublic ?? true;
    editing = true;
    void tick().then(() => (document.querySelector('.sa-edit input') as HTMLInputElement | null)?.focus());
  }

  async function save(): Promise<void> {
    if (!valid) return;
    saving = true;
    try {
      const s = await api.patch<Server>(`/servers/${server.id}`, {
        dnsDomainId: domainId || undefined,
        dnsSubdomain: name.trim().toLowerCase(),
        dnsName: name.trim().toLowerCase(),
        dnsPublic: isPublic
      });
      onsaved(s);
      editing = false;
      pushToast({
        title: s.dns?.hostname ? `${s.dns.hostname} saved` : 'Address updated',
        description: 'The DNS records follow in a moment.',
        tone: 'success'
      });
    } catch (err) {
      pushToast({ title: 'Could not save the address', description: errorMessage(err), tone: 'danger' });
    } finally {
      saving = false;
    }
  }

  const scopes = $derived.by(() => {
    const recs = server.dns?.records ?? [];
    return (['public', 'internal'] as const)
      .map((scope) => ({ scope, records: recs.filter((r) => r.scope === scope) }))
      .filter((g) => g.records.length);
  });
  const SCOPE = {
    internal: { title: 'At home', note: 'DNS of the home network' },
    public: { title: 'On the internet', note: 'Public DNS' }
  };
</script>

<section class="sa" aria-labelledby="sa-title">
  <header class="sa-head">
    <div class="sa-lead">
      <h2 id="sa-title">Join address</h2>
      {#if address && !editing}
        <div class="sa-addr"><CopyValue value={address} /></div>
      {:else if !editing}
        <p class="sa-none">
          No name yet.{fixedPort ? ` Players connect with the IP address and port ${fixedPort}.` : ''}
        </p>
      {/if}
    </div>
    {#if canEdit && !editing}
      <Button size="sm" variant="secondary" onclick={edit}>{server.dnsFqdn || server.dnsName ? 'Change' : 'Set address'}</Button>
    {/if}
  </header>

  <Reveal when={server.dnsWarning}><Callout tone="warning" word="DNS">{server.dnsWarning}</Callout></Reveal>
  <Swap key={editing}>
  {#if editing}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="sa-edit" onkeydown={(e) => { if (e.key === 'Escape') editing = false; else if (e.key === 'Enter' && valid) void save(); }}>
      <DnsNameField {info} bind:domainId bind:name bind:isPublic bind:valid except={server.id} srv={!!server.dnsSrvService} port={fixedPort} allowClear />
      <div class="sa-actions">
        <Button size="sm" variant="ghost" onclick={() => (editing = false)}>Cancel</Button>
        <Button size="sm" variant="primary" disabled={!valid} loading={saving} onclick={() => void save()}>Save</Button>
      </div>
    </div>
  {:else if server.dns}
    <Reveal when={server.dns.problem}><Callout tone="warning" word="Not published">{server.dns.problem}</Callout></Reveal>
    <div class="sa-scopes">
      {#each scopes as g (g.scope)}
        <div class="sa-scope">
          <div class="sa-scope-head"><strong>{SCOPE[g.scope].title}</strong><span>{SCOPE[g.scope].note}</span></div>
          <dl class="sa-recs">
            {#each g.records as r (r.kind + r.name)}
              <div class="sa-rec">
                <dt><span class="sa-kind">{r.kind}</span><span class="u-mono sa-name" title={r.name}>{r.name}</span></dt>
                <dd class="u-mono" title={r.value ?? undefined}>{#if r.value}{r.value}{:else}<span class="sa-wait">Pending</span>{/if}</dd>
              </div>
            {/each}
          </dl>
        </div>
      {/each}
    </div>
  {/if}
  </Swap>
</section>

<style>
  .sa { display: flex; flex-direction: column; gap: var(--space-4); padding: var(--space-4); border-radius: var(--radius-md); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); }
  .sa-head { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--space-4); }
  .sa-lead { display: flex; flex-direction: column; gap: var(--space-2); min-width: 0; }
  .sa-lead h2 { margin: 0; font-size: 14px; line-height: 20px; font-weight: 500; }
  .sa-none { margin: 0; font-size: 14px; line-height: 20px; color: var(--ink-muted); }
  .sa-edit { display: flex; flex-direction: column; gap: var(--space-3); max-width: 600px; }
  .sa-actions { display: flex; justify-content: flex-end; gap: var(--space-2); }
  .sa-scopes { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(320px, 100%), 1fr)); gap: var(--space-4) var(--space-8); }
  .sa-scope { display: flex; flex-direction: column; gap: var(--space-2); min-width: 0; }
  .sa-scope-head { display: flex; align-items: baseline; justify-content: space-between; gap: var(--space-3); font-size: 13px; line-height: 20px; }
  .sa-scope-head strong { font-weight: 500; }
  .sa-scope-head span { color: var(--ink-muted); }
  .sa-recs { display: flex; flex-direction: column; margin: 0; }
  .sa-rec { display: grid; grid-template-columns: 52px minmax(0, 1.3fr) minmax(0, 1fr); align-items: baseline; gap: var(--space-3); padding: var(--space-2) 0; font-size: 13px; line-height: 20px; border-top: 1px solid var(--line); }
  .sa-rec dt { display: contents; }
  .sa-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sa-kind { font-family: var(--font-mono); font-size: 12px; color: var(--ink-muted); }
  .sa-rec dd { margin: 0; min-width: 0; text-align: right; color: var(--ink-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sa-wait { font-family: var(--font-sans); color: var(--warning); }
</style>
