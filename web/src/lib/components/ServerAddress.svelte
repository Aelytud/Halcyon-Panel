<script lang="ts">
  /*
   * How players reach the server, in the Network tab: the address they type, and below it what makes
   * it work: hostname, public and internal DNS with their records, and the load balancer.
   */
  import { Button, Callout, ConfirmDialog, CopyValue, errorMessage, pushToast, Reveal, Swap, Switch } from '@aelytud/kronos-ui';
  import { tick, type Snippet } from 'svelte';
  import { api } from '$lib/api/client.js';
  import { gamePort, primaryAddress, type DnsInfo, type DnsRecord, type Server } from '$lib/types/halcyon.js';
  import DnsNameField from './DnsNameField.svelte';

  interface Props {
    server: Server;
    info: DnsInfo;
    canEdit: boolean;
    onsaved: (s: Server) => void;
    /** The load balancer, or the choice of one. */
    route: Snippet;
  }
  let { server, info, canEdit, onsaved, route }: Props = $props();

  let editing = $state(false);
  let domainId = $state('');
  let name = $state('');
  let isPublic = $state(false);
  let valid = $state(true);
  let busy = $state<'save' | 'public' | 'remove' | null>(null);
  let removing = $state(false);

  const game = $derived(gamePort(server));
  const address = $derived(primaryAddress(server));
  const fixedPort = $derived(game ? (game.allocatedPort ?? game.externalPort ?? game.port) : null);
  const hostname = $derived(server.dns?.hostname ?? server.dnsFqdn ?? null);
  const domain = $derived(info.domains.find((d) => d.id === server.dnsDomainId) ?? null);
  /** What a server without a hostname could be called. */
  const first = $derived(info.domains.find((d) => d.id === info.defaultDomainId) ?? info.domains[0] ?? null);
  const records = (scope: DnsRecord['scope']): DnsRecord[] => (server.dns?.records ?? []).filter((r) => r.scope === scope);

  function edit(): void {
    domainId = server.dnsDomainId ?? first?.id ?? '';
    name = hostname ? (server.dnsName ?? '') : server.slug;
    // A first hostname is reachable from the internet unless switched off.
    isPublic = hostname ? (server.dnsPublic ?? false) : true;
    editing = true;
    void tick().then(() => (document.querySelector('.sa-edit input') as HTMLInputElement | null)?.focus());
  }

  async function change(what: 'save' | 'public' | 'remove', body: Record<string, unknown>, done: (s: Server) => string): Promise<void> {
    busy = what;
    try {
      const s = await api.patch<Server>(`/servers/${server.id}`, body);
      onsaved(s);
      editing = false;
      removing = false;
      pushToast({ title: done(s), description: 'The DNS records follow in a moment.', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not change the hostname', description: errorMessage(err), tone: 'danger' });
    } finally {
      busy = null;
    }
  }
  function save(): void {
    if (!valid || busy) return;
    const sub = name.trim().toLowerCase();
    void change('save', { dnsDomainId: domainId || undefined, dnsSubdomain: sub, dnsName: sub, dnsPublic: isPublic }, (s) => `${s.dns?.hostname ?? s.dnsFqdn ?? 'Hostname'} saved`);
  }
</script>

{#snippet recordList(list: DnsRecord[])}
  <ul class="sa-recs">
    {#each list as r (r.kind + r.name)}
      <li>
        <span class="sa-kind">{r.kind}</span>
        <span class="u-mono">{r.name}</span>
        <span class="sa-to">{#if r.value}to <span class="u-mono">{r.value}</span>{:else}is being written{/if}</span>
      </li>
    {/each}
  </ul>
{/snippet}

<section class="sa" aria-labelledby="sa-title">
  <header class="sa-head">
    <div class="sa-lead">
      <h2 id="sa-title">Players connect to</h2>
      {#if address}
        <div class="sa-addr"><CopyValue value={address} /></div>
      {:else}
        <p class="sa-none">Your IP address{fixedPort ? ` and port ${fixedPort}` : ''}</p>
      {/if}
    </div>
    {#if canEdit && !editing && info.domains.length > 0}
      <Button size="sm" variant={hostname ? 'secondary' : 'primary'} onclick={edit}>{hostname ? 'Change hostname' : 'Set hostname'}</Button>
    {/if}
  </header>

  <Reveal when={server.dnsWarning}><Callout tone="warning" word="DNS">{server.dnsWarning}</Callout></Reveal>
  <Reveal when={server.dns?.problem}><Callout tone="warning" word="Not published">{server.dns?.problem}</Callout></Reveal>

  <Swap key={editing}>
    {#if editing}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="sa-edit" onkeydown={(e) => { if (e.key === 'Escape') editing = false; else if (e.key === 'Enter' && (e.target as Element).matches('input')) save(); }}>
        <DnsNameField {info} bind:domainId bind:name bind:isPublic bind:valid except={server.id} srv={!!server.dnsSrvService} port={fixedPort} />
        <div class="sa-actions">
          {#if hostname}<Button size="sm" variant="danger" onclick={() => (removing = true)}>Remove hostname</Button>{/if}
          <span class="sa-space"></span>
          <Button size="sm" variant="ghost" onclick={() => (editing = false)}>Cancel</Button>
          <Button size="sm" variant="primary" disabled={!valid} loading={busy === 'save'} onclick={save}>Save hostname</Button>
        </div>
      </div>
    {:else}
      <dl class="sa-rows">
        <div>
          <dt>{hostname && domain ? 'Domain' : 'Hostname'}</dt>
          <dd>
            {#if hostname}
              <span class="u-mono">{domain?.zone ?? hostname}</span>
            {:else}
              None
              {#if first}<span class="sa-note">Could be <span class="u-mono">{server.slug}.{first.zone}</span></span>{/if}
            {/if}
          </dd>
        </div>
        {#if hostname}
          <div>
            <dt>Public DNS</dt>
            <dd>
              {#if !info.public || domain?.publicEnabled === false}
                Off for this domain
              {:else if !server.dnsPublic}
                Off
                <span class="sa-note">The hostname only works in the home network.</span>
              {:else if records('public').length > 0}
                {@render recordList(records('public'))}
              {:else}
                On
              {/if}
            </dd>
            {#if canEdit && info.public && domain?.publicEnabled !== false}
              <Switch hideLabel label="Public DNS" checked={server.dnsPublic ?? false} disabled={busy !== null}
                onchange={(v) => void change('public', { dnsPublic: v }, () => (v ? 'Public DNS on' : 'Public DNS off'))} />
            {/if}
          </div>
          <div>
            <dt>Internal DNS</dt>
            <dd>
              {#if !info.internal || domain?.internalEnabled === false}
                Off for this domain
              {:else if records('internal').length > 0}
                {@render recordList(records('internal'))}
              {:else}
                On
              {/if}
            </dd>
          </div>
        {/if}
        <div>
          <dt>Load balancer</dt>
          <dd>
            {@render route()}
            {#if server.publicTarget}<span class="sa-note">Public address <span class="u-mono">{server.publicTarget}</span></span>{/if}
          </dd>
        </div>
      </dl>
    {/if}
  </Swap>
</section>

<ConfirmDialog
  open={removing}
  title={`Remove ${hostname ?? 'hostname'}?`}
  description="Its DNS records are deleted. Players then need the address with the port."
  confirmLabel="Remove hostname"
  tone="danger"
  loading={busy === 'remove'}
  onclose={() => (removing = false)}
  onconfirm={() => void change('remove', { dnsName: '' }, () => 'Hostname removed')}
/>

<style>
  .sa { display: flex; flex-direction: column; gap: var(--space-4); padding: var(--space-5); border-radius: var(--radius-lg); background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); }
  .sa-head { display: flex; flex-wrap: wrap; align-items: flex-end; justify-content: space-between; gap: var(--space-3) var(--space-4); }
  .sa-lead { min-width: 0; }
  .sa-lead h2 { margin: 0; font-size: 13px; line-height: 20px; font-weight: 500; color: var(--ink-muted); }
  .sa-none { margin: 0; font-size: 20px; line-height: 32px; font-weight: 500; }
  .sa .sa-addr :global(.u-copy) { max-width: 100%; height: auto; min-height: 32px; padding: 0; background: none; box-shadow: none; }
  .sa .sa-addr :global(.u-copy .u-copy-value) { font-size: 20px; line-height: 28px; font-weight: 500; white-space: normal; overflow-wrap: anywhere; }
  .sa-rows { margin: 0; }
  .sa-rows > div { display: grid; grid-template-columns: 140px minmax(0, 1fr) auto; align-items: center; gap: var(--space-1) var(--space-4); min-height: 48px; padding: var(--space-2) 0; border-top: 1px solid var(--line); font-size: 14px; line-height: 20px; }
  .sa-rows > div:last-child { padding-bottom: 0; }
  .sa-rows dt { font-weight: 500; }
  .sa-rows dd { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-1) var(--space-4); margin: 0; min-width: 0; overflow-wrap: anywhere; }
  .sa-note, .sa-to { color: var(--ink-muted); font-size: 13px; }
  .sa-recs { display: grid; grid-template-columns: auto auto 1fr; gap: var(--space-1) var(--space-3); margin: 0; padding: 0; list-style: none; }
  .sa-recs li { display: grid; grid-template-columns: subgrid; grid-column: 1 / -1; align-items: baseline; }
  .sa-kind { font-family: var(--font-mono); font-size: 12px; color: var(--ink-muted); }
  .sa-edit { max-width: 640px; padding-top: var(--space-4); }
  .sa-actions { display: flex; flex-wrap: wrap; gap: var(--space-2); margin-top: var(--space-4); }
  .sa-space { flex: 1; }
  @media (max-width: 640px) {
    .sa-rows > div { grid-template-columns: minmax(0, 1fr) auto; }
    .sa-rows dd { grid-row: 2; grid-column: 1 / -1; }
    .sa-recs li { display: flex; flex-wrap: wrap; gap: 0 var(--space-2); grid-column: 1 / -1; }
  }
</style>
