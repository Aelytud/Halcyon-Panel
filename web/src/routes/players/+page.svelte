<script lang="ts">
  import { Button, Callout, ConfirmDialog, EmptyState, ErrorState, ListSkeleton, PageHeader, PageLayout, Reveal, errorMessage, pushToast } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import PlayerGroupDrawer from '$lib/components/PlayerGroupDrawer.svelte';
  import { LIST_LABEL, playerCount } from '$lib/players.js';
  import { isAdmin, session } from '$lib/state/session.svelte.js';
  import type { PlayerGroup } from '$lib/types/halcyon.js';

  let groups = $state<PlayerGroup[]>([]);
  let loaded = $state(false);
  let error = $state<string | null>(null);
  let editing = $state<{ group: PlayerGroup | null } | null>(null);
  let deleting = $state<PlayerGroup | null>(null);
  let working = $state(false);

  async function load(): Promise<void> {
    try {
      groups = await api.get<PlayerGroup[]>('/player-groups');
      loaded = true;
      error = null;
    } catch (err) {
      error = errorMessage(err);
    }
  }
  $effect(() => void load());

  async function remove(): Promise<void> {
    if (!deleting || working) return;
    working = true;
    const { id, name } = deleting;
    try {
      await api.delete(`/player-groups/${id}`);
      pushToast({ title: `Deleted ${name}`, tone: 'info' });
      await load();
    } catch (err) {
      pushToast({ title: `Could not delete ${name}`, description: errorMessage(err), tone: 'danger' });
    } finally {
      working = false;
      deleting = null;
    }
  }

  const ownerOf = (g: PlayerGroup) => (isAdmin() && g.ownerName !== session.user?.username ? (g.ownerName ?? 'nobody') : null);
  const afterwards = (g: PlayerGroup) => {
    const on = (list: string) => g.servers.filter((s) => s.list === list).map((s) => s.serverName).join(', ');
    return [on('whitelist') && `Its players leave the whitelist of ${on('whitelist')}.`, on('blacklist') && `They can join ${on('blacklist')} again.`].filter(Boolean).join(' ') || 'No server uses it.';
  };
</script>

<PageLayout>
  {#snippet header()}
    <PageHeader breadcrumbs={[{ label: 'Game servers' }]} title="Player groups" description="Minecraft players you let in or keep out together, on as many servers as you like." loading={!loaded && !error}>
      {#snippet actions()}<Button size="sm" variant="primary" icon="plus" onclick={() => (editing = { group: null })}>New group</Button>{/snippet}
    </PageHeader>
  {/snippet}

  <Reveal when={error && loaded}><Callout tone="danger" word="No connection">{error}</Callout></Reveal>
  {#if !loaded && error}
    <ErrorState title="The groups could not be loaded" description={error} onretry={() => void load()} />
  {:else if !loaded}
    <ListSkeleton rows={3} />
  {:else if !groups.length}
    <EmptyState title="No groups yet" description="Put your friends into a group once, then add the group to the whitelist of a server under Players.">
      {#snippet action()}<Button icon="plus" onclick={() => (editing = { group: null })}>New group</Button>{/snippet}
    </EmptyState>
  {:else}
    <ul class="gr">
      {#each groups as g (g.id)}
        {@const owner = ownerOf(g)}
        <li>
          <div class="gr-text">
            <strong>{g.name}</strong>
            <span class="u-muted">{playerCount(g.players.length)}{g.players.length ? `: ${g.players.slice(0, 8).join(', ')}${g.players.length > 8 ? ` and ${g.players.length - 8} more` : ''}` : ''}{owner ? ` · kept by ${owner}` : ''}</span>
            <span class="u-muted">
              {#each g.servers as s, i (s.serverId + s.list)}{i ? ', ' : ''}<a href={`/servers/${s.serverId}?tab=players`}>{s.serverName}</a> ({LIST_LABEL[s.list].toLowerCase()}){:else}Not used on a server yet{/each}
            </span>
          </div>
          <Button size="sm" onclick={() => (editing = { group: g })}>Change</Button>
          <Button size="sm" variant="ghost" aria-label={`Delete ${g.name}`} onclick={() => (deleting = g)}>Delete</Button>
        </li>
      {/each}
    </ul>
  {/if}
</PageLayout>

<PlayerGroupDrawer
  open={Boolean(editing)}
  group={editing?.group}
  used={editing?.group?.servers.length ?? 0}
  onclose={() => (editing = null)}
  onsaved={(_, name) => {
    editing = null;
    pushToast({ title: `Saved ${name}`, tone: 'success' });
    return load();
  }}
/>

<ConfirmDialog open={Boolean(deleting)} title={`Delete ${deleting?.name ?? 'group'}?`} description={deleting ? afterwards(deleting) : ''} confirmLabel="Delete" tone="danger" loading={working} onclose={() => (deleting = null)} onconfirm={remove} />

<style>
  .gr { display: flex; flex-direction: column; margin: 0; padding: 0; list-style: none; box-shadow: inset 0 0 0 1px var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); }
  .gr li { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2); padding: var(--space-4) var(--space-5); }
  .gr li + li { border-top: 1px solid var(--line); }
  .gr-text { flex: 1 1 260px; min-width: 0; display: flex; flex-direction: column; gap: 2px; overflow-wrap: anywhere; }
  .gr-text strong { font-weight: 500; }
  .gr-text span { font-size: 13px; }
  .gr-text a { color: inherit; text-underline-offset: 3px; }
</style>
