<script lang="ts">
  import { CapacityBar } from '@aelytud/kronos-ui';
  import type { Size } from '$lib/quota.js';
  import type { PrincipalQuotaRecord } from '$lib/types/halcyon.js';

  /** What a contingent holds and how much of it is taken. Only what is limited is named. */
  interface Props {
    quota: PrincipalQuotaRecord;
    title?: string;
    /** What a server being set up would take on top, lighter in the bar. */
    adds?: Size & { servers: number };
    note?: string;
  }
  let { quota, title = 'Your contingent', adds = { cpu: 0, mem: 0, disk: 0, servers: 0 }, note }: Props = $props();

  const round = (n: number): number => Math.round(n * 10) / 10;
  const rows = $derived(
    [
      { label: 'CPU', unit: 'cores', per: 1000, limit: quota.cpuMillicores, used: quota.usage.cpuMillicores, add: adds.cpu },
      { label: 'Memory', unit: 'GiB', per: 1024, limit: quota.memoryMib, used: quota.usage.memoryMib, add: adds.mem },
      { label: 'Disk', unit: 'GiB', per: 1, limit: quota.storageGi, used: quota.usage.storageGi, add: adds.disk },
      { label: 'Servers', unit: '', per: 1, limit: quota.maxServers, used: quota.usage.serverCount, add: adds.servers }
    ].flatMap((r) => {
      if (r.limit == null) return [];
      const sum = r.used + (Number.isFinite(r.add) ? Math.max(0, r.add) : 0);
      return [{ ...r, limit: r.limit, sum, text: `${round(sum / r.per)} of ${round(r.limit / r.per)} ${r.unit}`.trim() }];
    })
  );
</script>

<section class="ct" aria-label={title}>
  <header>
    <h2>{title}</h2>
    <p>{note ?? 'CPU and memory count only while a server runs.'}</p>
  </header>
  <dl>
    {#each rows as r (r.label)}
      <div>
        <dt>{r.label}</dt>
        <dd class:is-over={r.sum > r.limit}>{r.text}</dd>
        <CapacityBar total={r.limit} reserved={r.sum} primary={r.used} label={`${r.label}: ${r.text}`} />
      </div>
    {/each}
  </dl>
</section>

<style>
  .ct { display: flex; flex-direction: column; gap: var(--space-4); padding: var(--space-4) var(--space-5); border-radius: 14px; background: var(--bg-100); box-shadow: inset 0 0 0 1px var(--line-strong); }
  header { display: flex; flex-wrap: wrap; align-items: baseline; justify-content: space-between; gap: var(--space-1) var(--space-4); }
  h2 { margin: 0; font-size: 15px; font-weight: 600; }
  p { margin: 0; font-size: 13px; color: var(--ink-muted); }
  dl { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: var(--space-4) var(--space-6); margin: 0; }
  dl div { display: grid; grid-template-columns: auto 1fr; gap: var(--space-2); min-width: 0; font-size: 13px; }
  dl :global(.capacity) { grid-column: 1 / -1; }
  dt { color: var(--ink-muted); }
  dd { margin: 0; text-align: right; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .is-over { color: var(--danger); }
</style>
