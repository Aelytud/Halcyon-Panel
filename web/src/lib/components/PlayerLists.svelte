<script lang="ts">
  import { Button, Callout, EmptyState, ErrorState, Icon, ListSkeleton, Reveal, Select, Switch, TagInput, errorMessage, pushToast, reveal } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { pollVisible } from '$lib/poll.js';
  import { LIST_LABEL, nameProblem, playerCount } from '$lib/players.js';
  import { hasPerm } from '$lib/state/session.svelte.js';
  import PlayerGroupDrawer from './PlayerGroupDrawer.svelte';
  import type { PlayerGroup, PlayerListName, PlayerListView, ServerPlayers } from '$lib/types/halcyon.js';

  /** Who may join a Minecraft server and who may not. */
  interface Props {
    serverId: string;
    running: boolean;
    canEdit: boolean;
  }
  let { serverId, running, canEdit }: Props = $props();

  const LISTS: PlayerListName[] = ['whitelist', 'blacklist'];
  const NEW = 'new';

  let data = $state<ServerPlayers | null>(null);
  let groups = $state<PlayerGroup[]>([]);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let adding = $state<Record<PlayerListName, string[]>>({ whitelist: [], blacklist: [] });
  let openGroups = $state<string[]>([]);
  let drawer = $state<{ list: PlayerListName; group: { id: string; name: string; players: string[] } | null } | null>(null);

  const canGroups = $derived(canEdit && hasPerm('server.console.write'));
  const base = $derived(`/servers/${serverId}/players`);

  // An answer that was on its way before a change must not bring back the old lists.
  let generation = 0;
  async function load(): Promise<void> {
    const asked = generation;
    const from = base;
    try {
      const next = await api.get<ServerPlayers>(from);
      if (asked !== generation || from !== base) return;
      data = next;
      error = null;
    } catch (err) {
      if (asked === generation && from === base) error = errorMessage(err);
    }
  }
  async function loadGroups(): Promise<void> {
    if (!canGroups) return;
    try {
      groups = await api.get<PlayerGroup[]>('/player-groups');
    } catch {
      groups = [];
    }
  }

  $effect(() => {
    void base;
    data = null;
    error = null;
    return pollVisible(load, 3000);
  });
  $effect(() => void loadGroups());

  async function change(failed: string, work: () => Promise<ServerPlayers>): Promise<boolean> {
    if (busy) return false;
    busy = true;
    generation++;
    try {
      const next = await work();
      generation++;
      data = next;
      return true;
    } catch (err) {
      pushToast({ title: failed, description: errorMessage(err), tone: 'danger' });
      return false;
    } finally {
      busy = false;
    }
  }

  async function add(list: PlayerListName): Promise<void> {
    if (!adding[list].length) return;
    if (await change('Could not add the players', () => api.post<ServerPlayers>(`${base}/${list}`, { players: adding[list] }))) adding[list] = [];
  }
  const remove = (list: PlayerListName, name: string) => change(`Could not remove ${name}`, () => api.delete<ServerPlayers>(`${base}/${list}/${encodeURIComponent(name)}`));
  const attach = (list: PlayerListName, id: string) => change('Could not add the group', () => api.put<ServerPlayers>(`${base}/${list}/groups/${id}`));
  const detach = (list: PlayerListName, id: string) => change('Could not remove the group', () => api.delete<ServerPlayers>(`${base}/${list}/groups/${id}`));
  const turn = (whitelistOn: boolean) => change('Could not change the whitelist', () => api.patch<ServerPlayers>(base, { whitelistOn }));
  const retry = () => change('Could not try again', () => api.post<ServerPlayers>(`${base}/retry`, {}));

  function pick(list: PlayerListName, id: string): void {
    if (id === NEW) drawer = { list, group: null };
    else if (id) void attach(list, id);
  }
  async function saved(id: string): Promise<void> {
    const made = drawer;
    drawer = null;
    if (made && !made.group) await attach(made.list, id);
    else await load();
    await loadGroups();
  }

  const total = (v: PlayerListView) => new Set([...v.players, ...v.groups.flatMap((g) => g.players)].map((n) => n.toLowerCase())).size;
  const freeGroups = (v: PlayerListView) => groups.filter((g) => !v.groups.some((x) => x.id === g.id));
  const nobody = $derived(Boolean(data?.whitelistOn && !total(data.whitelist)));
  const about = $derived<Record<PlayerListName, string>>({
    whitelist: !data || data.whitelistOn === null ? 'Start the server once to see if the whitelist is on.' : data.whitelistOn ? 'Only these players can join.' : 'Everybody can join. The list counts once the whitelist is on.',
    blacklist: 'These players cannot join. Somebody who is playing is kicked.'
  });
  const usedBy = (id?: string) => groups.find((g) => g.id === id)?.servers.length ?? 0;
</script>

{#if error && !data}
  <ErrorState title="The players could not be loaded" description={error} onretry={() => void load()} />
{:else if !data}
  <ListSkeleton rows={4} />
{:else}
  <div class="pl">
    {#each LISTS as list (list)}
      {@const view = data[list]}
      <section class="pl-list" aria-labelledby={`pl-${list}`}>
        <header>
          <div>
            <!-- Next to the title, so nothing moves when it comes and goes. -->
            <div class="pl-title">
              <h2 id={`pl-${list}`}>{LIST_LABEL[list]}</h2>
              {#if data.pending}
                <span class="pl-wait u-muted" role="status" title={running ? 'The game gets the changes as soon as it answers.' : 'The server is off. The changes count from the next start.'}><Icon name={running ? 'spinner' : 'clock'} size={14} />{running ? 'Updating' : 'From the next start'}</span>
              {/if}
            </div>
            <p class="u-muted">{about[list]}</p>
          </div>
          {#if list === 'whitelist'}
            {#key `${data.whitelistOn}${busy}`}
              <Switch label={data.whitelistOn ? 'On' : 'Off'} checked={data.whitelistOn ?? false} disabled={!canEdit || busy} onchange={(v) => void turn(v)} />
            {/key}
          {/if}
        </header>

        {#if list === 'whitelist' && nobody}
          <Callout tone="warning" word="Nobody can join">The whitelist is on, but empty.</Callout>
        {/if}
        <Reveal when={view.notAdded.length}>
          <Callout tone="warning" word="Not found">
            The game does not know {view.notAdded.join(', ')}. Check the spelling.
            {#snippet action()}{#if canEdit}<Button size="sm" loading={busy} onclick={() => void retry()}>Try again</Button>{/if}{/snippet}
          </Callout>
        </Reveal>
        <Reveal when={view.notRemoved.length}>
          <Callout tone="warning" word="Still on the list">
            The game did not remove {view.notRemoved.join(', ')}.
            {#snippet action()}{#if canEdit}<Button size="sm" loading={busy} onclick={() => void retry()}>Try again</Button>{/if}{/snippet}
          </Callout>
        </Reveal>

        {#if canEdit}
          <form class="pl-add" onsubmit={(e) => (e.preventDefault(), void add(list))}>
            <TagInput bind:value={adding[list]} label="Add players" placeholder="Minecraft name" validate={nameProblem} />
            <Button type="submit" variant={adding[list].length ? 'primary' : 'secondary'} loading={busy && adding[list].length > 0}>Add</Button>
          </form>
          {#if canGroups}
            {#key view.groups.length + groups.length + (drawer ? 1 : 0)}
              <Select
                value=""
                label="Add a group"
                placeholder="Choose a group"
                disabled={busy}
                options={[...freeGroups(view).map((g) => ({ value: g.id, label: g.name, hint: playerCount(g.players.length) })), { value: NEW, label: 'New group…' }]}
                onchange={(v) => pick(list, v)}
              />
            {/key}
          {/if}
        {/if}

        {#if view.groups.length || view.players.length}
          <ul class="pl-rows">
            {#each view.groups as g (g.id)}
              {@const key = `${list}-${g.id}`}
              {@const shown = openGroups.includes(key)}
              <li>
                <button type="button" class="pl-group" aria-expanded={shown} onclick={() => (openGroups = shown ? openGroups.filter((x) => x !== key) : [...openGroups, key])}>
                  <Icon name="users" size={16} />
                  <span><strong>{g.name}</strong><span class="u-muted">{playerCount(g.players.length)}{g.canEdit || !g.ownerName ? '' : `, kept by ${g.ownerName}`}</span></span>
                </button>
                {#if canEdit && g.canEdit}<Button size="sm" variant="ghost" onclick={() => (drawer = { list, group: g })}>Change</Button>{/if}
                {#if canEdit}<Button size="sm" variant="ghost" disabled={busy} aria-label={`Remove group ${g.name}`} onclick={() => void detach(list, g.id)}>Remove</Button>{/if}
                {#if shown}<p class="pl-members" transition:reveal>{g.players.join(', ') || 'Nobody is in this group yet.'}</p>{/if}
              </li>
            {/each}
            {#each view.players as name (name)}
              <li>
                <span class="pl-name">{name}</span>
                {#if canEdit}<Button size="sm" variant="ghost" disabled={busy} aria-label={`Remove ${name}`} onclick={() => void remove(list, name)}>Remove</Button>{/if}
              </li>
            {/each}
          </ul>
        {:else}
          <EmptyState align="start" title={list === 'whitelist' ? 'Nobody on the whitelist' : 'Nobody is blocked'} description={list === 'whitelist' ? 'Add your friends one by one, or a whole group.' : 'Players you add here can no longer join.'} />
        {/if}
      </section>
    {/each}
  </div>
{/if}

<PlayerGroupDrawer open={Boolean(drawer)} group={drawer?.group} used={usedBy(drawer?.group?.id)} onclose={() => (drawer = null)} onsaved={saved} />

<style>
  .pl { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 380px), 1fr)); align-items: start; gap: var(--space-5); }
  .pl-list { display: flex; flex-direction: column; gap: var(--space-4); min-width: 0; padding: var(--space-5); box-shadow: inset 0 0 0 1px var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); }
  .pl-list header { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--space-4); }
  .pl-title { display: flex; align-items: center; gap: var(--space-3); margin-bottom: 2px; }
  .pl-list h2 { margin: 0; font-size: 16px; font-weight: 600; }
  .pl-list header p { margin: 0; font-size: 13px; }
  /* Quick changes finish before it shows. */
  .pl-wait { display: inline-flex; align-items: center; gap: var(--space-1); font-size: 13px; line-height: 18px; white-space: nowrap; animation: pl-wait 200ms 400ms both; }
  @keyframes pl-wait { from { opacity: 0; } }
  .pl-add { display: flex; align-items: flex-end; gap: var(--space-2); }
  .pl-add > :global(.u-field) { flex: 1; min-width: 0; }
  .pl-rows { display: flex; flex-direction: column; margin: 0; padding: 0; list-style: none; }
  .pl-rows li { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-1); min-height: 44px; border-top: 1px solid var(--line); }
  .pl-name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .pl-group { flex: 1; min-width: 0; display: flex; align-items: center; gap: var(--space-3); padding: var(--space-2) 0; border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; }
  .pl-group > span { display: flex; flex-direction: column; min-width: 0; overflow-wrap: anywhere; }
  .pl-group strong { font-weight: 500; }
  .pl-group .u-muted { font-size: 13px; }
  .pl-group:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .pl-members { flex-basis: 100%; margin: 0; padding: 0 0 var(--space-3) calc(var(--space-4) + var(--space-3)); color: var(--ink-muted); font-size: 13px; overflow-wrap: anywhere; }
</style>
