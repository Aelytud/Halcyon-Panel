<script lang="ts">
  import { untrack } from 'svelte';
  import { Button, Input, Reveal, Select, Switch, describeCron, errorMessage, nextRuns, pushToast } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import { DEFAULT_KEEP, EVERY_DAY, cronOf, keepOf, keepOptions, planOf } from '$lib/autobackup.js';
  import type { ScheduleRecord } from '$lib/types/halcyon.js';

  /** Regular backups in plain words. Behind it is an ordinary schedule, also found under Schedules. */
  interface Props {
    serverId: string;
    schedules: ScheduleRecord[];
    /** Time zone of the person looking. */
    here: string;
    onsaved: (saved: ScheduleRecord) => void;
    /** Opens the full editor for schedules this form cannot show. */
    onedit: (schedule: ScheduleRecord) => void;
    onshowall: () => void;
  }
  let { serverId, schedules, here, onsaved, onedit, onshowall }: Props = $props();

  const DAYS: [number, string, string][] = [[1, 'Mon', 'Monday'], [2, 'Tue', 'Tuesday'], [3, 'Wed', 'Wednesday'], [4, 'Thu', 'Thursday'], [5, 'Fri', 'Friday'], [6, 'Sat', 'Saturday'], [0, 'Sun', 'Sunday']];

  const all = $derived(schedules.filter((s) => s.action === 'backup').sort((a, b) => a.createdAt.localeCompare(b.createdAt)));
  // The one that runs comes first, then the one this form can show.
  const current = $derived(all.find((s) => s.enabled && planOf(s.cronExpr)) ?? all.find((s) => s.enabled) ?? all.find((s) => planOf(s.cronExpr)) ?? all[0] ?? null);
  const others = $derived(all.length - (current ? 1 : 0));
  const saved = $derived(current ? planOf(current.cronExpr) : { days: EVERY_DAY, time: '04:00' });
  const savedKeep = $derived(current ? keepOf(current.payload) : DEFAULT_KEEP);
  const zone = $derived(current?.timezone ?? here);
  const on = $derived(current?.enabled ?? false);

  let days = $state<number[]>([]);
  let time = $state('');
  let keep = $state('');
  let saving = $state(false);

  // What was typed stays when the list is loaded again without a change.
  const savedKey = $derived(JSON.stringify([serverId, current?.id, saved, savedKeep]));
  $effect(() => {
    void savedKey;
    untrack(reset);
  });
  function reset(): void {
    days = [...(saved?.days ?? [])];
    time = saved?.time ?? '';
    keep = String(savedKeep);
  }

  const cron = $derived(saved && days.length && time ? cronOf({ days, time }) : null);
  const dirty = $derived(Boolean(current && saved) && (cron !== cronOf(saved!) || keep !== String(savedKeep)));
  const next = $derived(on && current && zone === here ? nextRuns(current.cronExpr, 1)[0] : undefined);
  const nextText = $derived(next?.toLocaleString('en-GB', { weekday: 'long', day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' }));
  const status = $derived(
    !on || !current ? 'Off. Only the backups you make yourself.' : nextText ? `Next backup: ${nextText}` : `${describeCron(current.cronExpr)}${zone === here ? '' : ` (${zone})`}`
  );

  function toggleDay(day: number): void {
    days = days.includes(day) ? days.filter((d) => d !== day) : [...days, day].sort();
  }

  async function send(body: Record<string, unknown>): Promise<void> {
    if (saving) return;
    saving = true;
    try {
      const base = `/servers/${serverId}/schedules`;
      onsaved(current ? await api.patch<ScheduleRecord>(`${base}/${current.id}`, body) : await api.post<ScheduleRecord>(base, body));
      pushToast({ title: body.enabled === false ? 'Automatic backups are off' : body.enabled ? 'Automatic backups are on' : 'Automatic backups saved', tone: 'success' });
    } catch (err) {
      pushToast({ title: 'Could not save automatic backups', description: errorMessage(err), tone: 'danger' });
    } finally {
      saving = false;
    }
  }
  const turn = (enabled: boolean) =>
    send(current ? { enabled } : { name: 'Automatic backup', action: 'backup', cronExpr: cronOf({ days: EVERY_DAY, time: '04:00' }), timezone: here, payload: { keep: DEFAULT_KEEP }, enabled });
  const save = () => send({ cronExpr: cron, payload: { ...current?.payload, keep: Number(keep) } });
</script>

<section class="ab" aria-label="Automatic backups">
  {#key `${on}${saving}`}
    <Switch label="Automatic backups" description={status} checked={on} disabled={saving} onchange={(v) => void turn(v)} />
  {/key}
  <Reveal when={on}>
    {#if saved}
      <form class="ab-form" onsubmit={(e) => (e.preventDefault(), void save())}>
        <div class="ab-field" role="group" aria-label="Days">
          <span class="ab-label">Days</span>
          <div class="ab-days">
            {#each DAYS as [day, short, name] (day)}
              <button type="button" aria-pressed={days.includes(day)} aria-label={name} onclick={() => toggleDay(day)}>{short}</button>
            {/each}
          </div>
        </div>
        <div class="ab-time"><Input type="time" required bind:value={time} label="Time" /></div>
        <div class="ab-keep"><Select bind:value={keep} label="Keep" options={keepOptions(savedKeep)} /></div>
        {#if dirty}
          <div class="ab-actions">
            <Button variant="ghost" onclick={reset}>Cancel</Button>
            <Button variant="primary" type="submit" loading={saving} disabled={!cron}>Save</Button>
          </div>
        {/if}
      </form>
      <p class="u-muted ab-note">
        {#if !days.length}Choose at least one day, or turn automatic backups off.{:else}Older automatic backups are deleted when a new one is made. Backups you make yourself stay.{/if}
        {#if zone !== here}The time counts in {zone}.{/if}
      </p>
    {:else if current}
      <div class="ab-form"><Button size="sm" onclick={() => onedit(current)}>Change</Button></div>
    {/if}
  </Reveal>
  {#if others > 0}
    <p class="u-muted ab-note">{others === 1 ? 'One more backup plan is' : `${others} more backup plans are`} under <button type="button" class="ab-link" onclick={onshowall}>Schedules</button>.</p>
  {/if}
</section>

<style>
  .ab { display: flex; flex-direction: column; gap: var(--space-3); padding: var(--space-4) var(--space-5); box-shadow: inset 0 0 0 1px var(--line-strong); border-radius: var(--radius-md); background: var(--bg-100); }
  .ab-form { display: flex; flex-wrap: wrap; align-items: flex-end; gap: var(--space-4); padding-top: var(--space-2); }
  .ab-field { display: flex; flex-direction: column; gap: 6px; }
  .ab-label { font-size: 13px; line-height: 18px; font-weight: 500; }
  .ab-days { display: flex; flex-wrap: wrap; gap: var(--space-1); }
  .ab-days button { min-width: 44px; height: var(--control-md); padding: 0 var(--space-2); border: 1px solid var(--line-strong); border-radius: var(--radius-sm); background: none; color: var(--ink-muted); font: inherit; font-size: 13px; cursor: pointer; }
  .ab-days button:hover { border-color: var(--control-border-hover); }
  .ab-days button[aria-pressed='true'] { border-color: var(--control-border-active); background: var(--bg-300); color: var(--ink); font-weight: 500; }
  .ab-days button:focus-visible, .ab-link:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .ab-time { width: 130px; }
  .ab-keep { width: 160px; }
  .ab-actions { display: flex; gap: var(--space-2); margin-left: auto; }
  .ab-note { margin: var(--space-3) 0 0; font-size: 13px; }
  .ab > .ab-note { margin-top: 0; }
  .ab-link { padding: 0; border: 0; background: none; color: inherit; font: inherit; text-decoration: underline; text-underline-offset: 3px; cursor: pointer; }
</style>
