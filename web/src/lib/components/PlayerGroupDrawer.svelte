<script lang="ts">
  import { untrack } from 'svelte';
  import { Button, Callout, Drawer, Input, Reveal, TagInput, errorMessage } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { nameProblem } from '$lib/players.js';

  /** Makes or changes a group of players. */
  interface Props {
    open: boolean;
    /** The group to change; without one a new group is made. */
    group?: { id: string; name: string; players: string[] } | null;
    /** How many server lists follow this group. */
    used?: number;
    onclose: () => void;
    onsaved: (id: string, name: string) => void | Promise<void>;
  }
  let { open, group = null, used = 0, onclose, onsaved }: Props = $props();

  let name = $state('');
  let players = $state<string[]>([]);
  let error = $state<string | null>(null);
  let saving = $state(false);

  $effect(() => {
    if (open)
      untrack(() => {
        name = group?.name ?? '';
        players = [...(group?.players ?? [])];
        error = null;
      });
  });

  async function save(): Promise<void> {
    if (saving) return;
    if (!name.trim()) {
      error = 'Give the group a name.';
      return;
    }
    saving = true;
    error = null;
    try {
      const body = { name: name.trim(), players };
      const { id } = group ? await api.put<{ id: string }>(`/player-groups/${group.id}`, body) : await api.post<{ id: string }>('/player-groups', body);
      await onsaved(id, body.name);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      saving = false;
    }
  }
</script>

<Drawer {open} size="md" title={group ? `Change ${group.name}` : 'New player group'} description="Put the group on the whitelist or blacklist of as many servers as you like." {onclose}>
  <div class="pg-stack">
    <Input bind:value={name} label="Name" placeholder="Friends" maxlength={60} />
    <TagInput bind:value={players} label="Players" placeholder="Minecraft name" hint="Enter or comma adds a name. You can paste a whole list." validate={nameProblem} />
    {#if used > 0}<p class="u-muted">{used === 1 ? 'One list follows' : `${used} lists follow`} this group. Players you add or remove change there too.</p>{/if}
    <Reveal when={error}><Callout tone="danger" word="Not saved">{error}</Callout></Reveal>
  </div>
  {#snippet footer()}
    <Button variant="ghost" onclick={onclose}>Cancel</Button>
    <Button variant="primary" loading={saving} onclick={() => void save()}>{group ? 'Save' : 'Create group'}</Button>
  {/snippet}
</Drawer>

<style>
  .pg-stack { display: flex; flex-direction: column; gap: var(--space-4); }
  .pg-stack p { margin: 0; font-size: 13px; }
</style>
