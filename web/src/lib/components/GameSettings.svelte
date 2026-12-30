<script lang="ts">
  import { Button, Callout, Card, EmptyState, ErrorState, Input, ListSkeleton, Reveal, Select, SettingRow, Slider, StickySaveBar, Switch, Textarea, errorMessage, pushToast } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { motdLines } from '$lib/motd.js';
  import { pollVisible } from '$lib/poll.js';
  import type { GameField, GameSettings, Server } from '$lib/types/halcyon.js';

  /** Settings of the game itself: how it looks in the server list, slots, distances, rules. */
  interface Props {
    server: Server;
    running: boolean;
    canEdit: boolean;
    canRestart: boolean;
    restarting: boolean;
    savingPicture: boolean;
    onrestart: () => void;
    onpicture: (file: File | null) => void;
  }
  let { server, running, canEdit, canRestart, restarting, savingPicture, onrestart, onpicture }: Props = $props();

  let data = $state<GameSettings | null>(null);
  let error = $state<string | null>(null);
  let saving = $state(false);
  /** Only what somebody changed here and has not saved yet. */
  let draft = $state<Record<string, string>>({});
  let picker = $state<HTMLInputElement>();

  const path = $derived(`/servers/${server.id}/game-settings`);

  // An answer that was on its way before saving must not bring back the old values.
  let generation = 0;
  async function load(): Promise<void> {
    const asked = generation;
    const from = path;
    try {
      const next = await api.get<GameSettings>(from);
      if (asked !== generation || from !== path) return;
      data = next;
      error = null;
    } catch (err) {
      if (asked === generation && from === path) error = errorMessage(err);
    }
  }
  $effect(() => {
    void path;
    data = null;
    error = null;
    draft = {};
    return pollVisible(load, 10_000);
  });

  const saved = (f: GameField) => f.wanted ?? f.value;
  const value = (f: GameField) => draft[f.key] ?? saved(f);
  const valueOf = (key: string, fallback: string) => {
    const f = data?.fields.find((x) => x.key === key);
    return f ? value(f) : fallback;
  };
  function set(f: GameField, v: string): void {
    if (v === saved(f)) delete draft[f.key];
    else draft[f.key] = v;
  }

  function problem(f: GameField): string | undefined {
    const v = value(f);
    if (f.kind.type === 'number') {
      const n = Number(v);
      if (!/^\d+$/.test(v.trim())) return 'A whole number, 0 or more';
      if (n > f.kind.max) return 'Too big for the game';
      if (n < f.kind.min) return `At least ${f.kind.min}`;
    }
    if (f.kind.type === 'text') {
      if (v.split('\n').length > f.kind.lines) return `At most ${f.kind.lines} lines`;
      if (v.length > f.kind.maxLength) return `At most ${f.kind.maxLength} characters`;
    }
    if (f.key === 'resource-pack' && v && !/^https?:\/\//.test(v)) return 'An address with https://';
    return undefined;
  }

  const groups = $derived([...new Set((data?.fields ?? []).map((f) => f.group))].map((name) => ({ name, fields: data!.fields.filter((f) => f.group === name) })));
  const waiting = $derived((data?.fields ?? []).filter((f) => f.wanted !== undefined));
  const dirty = $derived(Object.keys(draft).length > 0);
  const broken = $derived((data?.fields ?? []).find((f) => draft[f.key] !== undefined && problem(f)));
  const lines = $derived(motdLines(valueOf('motd', 'A Minecraft Server')));

  async function save(): Promise<void> {
    if (broken || saving) return;
    saving = true;
    generation++;
    try {
      const sent = { ...draft };
      const next = await api.patch<GameSettings>(path, { values: sent });
      generation++;
      data = next;
      for (const [k, v] of Object.entries(sent)) if (draft[k] === v) delete draft[k];
      pushToast({ title: 'Game settings saved', description: running ? 'They count after a restart.' : 'They count from the next start.', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save the settings', description: errorMessage(err), tone: 'danger' });
    } finally {
      saving = false;
    }
  }
  const short = (f: GameField) => f.kind.type === 'number' && f.kind.max - f.kind.min <= 32;
</script>

{#if error && !data}
  <ErrorState title="The game settings could not be loaded" description={error} onretry={load} />
{:else if !data}
  <ListSkeleton rows={6} />
{:else if !data.supported}
  <EmptyState title="Nothing to set here" description="The settings of this game are under Startup and in its files." />
{:else}
  <div class="gs">
    <Reveal when={waiting.length > 0}>
      <Callout tone="info" word="Not in the game yet">
        {waiting.map((f) => f.label).join(', ')}: {waiting.length === 1 ? 'counts' : 'count'} from the next start.
        {#snippet action()}
          {#if running && canRestart}<Button size="sm" loading={restarting} onclick={onrestart}>Restart now</Button>{/if}
        {/snippet}
      </Callout>
    </Reveal>
    <Reveal when={!data.seenAt}>
      <Callout tone="info" word="Not started yet">These are the usual values of the game. After the first start you see everything this version can do.</Callout>
    </Reveal>

    <div class="gs-preview" aria-label="How players see the server in the game">
      <img src={server.iconRevision ? `/api/v1/servers/${server.id}/icon?v=${server.iconRevision}` : '/logo.svg'} alt="" />
      <div class="gs-entry">
        <div class="gs-top"><strong>{server.name}</strong><span>0/{valueOf('max-players', '20')}</span></div>
        {#each lines as parts, i (i)}
          <p>{#each parts as p, j (j)}<span style:color={p.color} class:gs-b={p.bold} class:gs-i={p.italic} class:gs-u={p.underline} class:gs-s={p.strike}>{p.text}</span>{/each}&nbsp;</p>
        {/each}
      </div>
    </div>

    {#each groups as g (g.name)}
      <Card title={g.name}>
        <div class="gs-rows">
        {#if g.name === 'Server list'}
          <SettingRow title="Picture" description="Shown here and, after the next start, next to the server in the game. A server-icon.png you put into the files yourself stays until you choose one here.">
            {#if canEdit}
              <input hidden type="file" bind:this={picker} accept="image/jpeg,image/png,image/webp" onchange={(e) => {
                const file = e.currentTarget.files?.[0];
                e.currentTarget.value = '';
                if (file) onpicture(file);
              }} />
              {#if server.iconRevision}<Button variant="ghost" disabled={savingPicture} onclick={() => onpicture(null)}>Use the Halcyon logo</Button>{/if}
              <Button icon="upload" loading={savingPicture} onclick={() => picker?.click()}>Change</Button>
            {/if}
          </SettingRow>
        {/if}
        {#each g.fields as f (f.key)}
          {@const kind = f.kind}
          <SettingRow title={f.label} description={f.description || undefined} note={f.wanted !== undefined && data.seenAt ? 'Counts from the next start' : undefined}>
            <div class={['gs-control', kind.type === 'text' ? 'is-text' : kind.type === 'switch' ? 'is-switch' : short(f) ? 'is-slider' : 'is-field']}>
              {#if kind.type === 'switch'}
                <Switch label={f.label} hideLabel checked={value(f) === 'true'} disabled={!canEdit} onchange={(on) => set(f, String(on))} />
              {:else if kind.type === 'choice'}
                <Select aria-label={f.label} value={value(f)} disabled={!canEdit} options={kind.options.map(([v, label]) => ({ value: v, label }))} onchange={(v) => set(f, v)} />
              {:else if kind.type === 'text' && kind.lines > 1}
                <Textarea aria-label={f.label} rows={kind.lines} value={value(f)} disabled={!canEdit} error={problem(f)} hint="Colors work with § codes, such as §6 for gold." oninput={(e) => set(f, e.currentTarget.value)} />
              {:else if kind.type === 'text'}
                <Input aria-label={f.label} value={value(f)} disabled={!canEdit} error={problem(f)} placeholder="https://" oninput={(e) => set(f, e.currentTarget.value.trim())} />
              {:else if short(f) && canEdit}
                <Slider label={f.label} min={kind.min} max={kind.max} value={Number(value(f))} unit={kind.unit} onchange={(v) => set(f, String(v))} />
              {:else if kind.type === 'number'}
                <Input aria-label={f.label} type="number" min={kind.min} max={kind.max} value={value(f)} disabled={!canEdit} error={problem(f)} suffix={kind.unit || undefined} oninput={(e) => set(f, e.currentTarget.value)} />
              {/if}
            </div>
          </SettingRow>
        {/each}
        </div>
      </Card>
    {/each}
  </div>
  <StickySaveBar
    dirty={canEdit && dirty}
    {saving}
    error={broken ? `${broken.label}: ${problem(broken)}` : null}
    summary="Unsaved game settings"
    onsave={save}
    ondiscard={() => (draft = {})}
  />
{/if}

<style>
  .gs { display: flex; flex-direction: column; gap: var(--space-4); }
  /* The dark row of the game's own server list, in both themes. */
  .gs-preview { display: flex; align-items: center; gap: var(--space-4); padding: var(--space-4); border-radius: var(--radius-md); background: rgb(27 27 27); color: rgb(255 255 255); }
  .gs-preview img { width: 64px; height: 64px; flex: none; object-fit: cover; }
  .gs-entry { flex: 1; min-width: 0; font-size: 14px; line-height: 20px; }
  .gs-top { display: flex; justify-content: space-between; gap: var(--space-4); }
  .gs-top strong { min-width: 0; overflow-wrap: anywhere; font-weight: 500; }
  .gs-top span, .gs-entry p { color: rgb(170 170 170); }
  .gs-entry p { margin: 0; overflow-wrap: anywhere; white-space: pre-wrap; }
  .gs-b { font-weight: 700; }
  .gs-i { font-style: italic; }
  .gs-u { text-decoration: underline; }
  .gs-s { text-decoration: line-through; }
  .gs-control.is-field { width: 160px; }
  .gs-control.is-slider { width: 320px; }
  /* The row names the slider already, so its own label is for screen readers only. */
  .gs-control.is-slider :global(.u-field) { flex-direction: row; align-items: center; gap: var(--space-4); }
  .gs-control.is-slider :global(.u-slider-head) { flex: none; justify-content: flex-end; width: 76px; }
  .gs-control.is-slider :global(.u-slider) { flex: 1; min-width: 0; }
  .gs-control.is-slider :global(.u-field-label) { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .gs-rows { margin-bottom: calc(-1 * var(--space-3)); }
  .gs-control.is-text { width: 360px; }
  @media (max-width: 720px) {
    .gs :global(.u-setting:not(:has(.is-switch))) { grid-template-columns: minmax(0, 1fr); gap: var(--space-3); }
    .gs :global(.u-setting:not(:has(.is-switch)) .u-setting-control) { justify-content: flex-start; }
    .gs-control.is-slider, .gs-control.is-text { width: 100%; }
    .gs :global(.u-setting-control:has(.is-slider, .is-text)) { width: 100%; }
  }
</style>
