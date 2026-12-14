<script lang="ts">
  /*
   * The server's own name: "survival" + ".play.example.com". Checks availability while typing
   * (debounced), says what players will type and lets you publish it on the internet too.
   */
  import { Icon, Input, Switch } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import type { DnsInfo, DnsNameCheck } from '$lib/types/halcyon.js';

  interface Props {
    info: DnsInfo;
    name?: string;
    isPublic?: boolean;
    /** Server being edited: its current name is not "taken". */
    except?: string | null;
    /** Game looks up SRV records, so the port is never needed. */
    srv?: boolean;
    port?: number | null;
    /** True when the name is empty or available. */
    valid?: boolean;
    error?: string;
  }
  let { info, name = $bindable(''), isPublic = $bindable(false), except = null, srv = false, port = null, valid = $bindable(true), error }: Props = $props();

  let check = $state<{ for: string; result: DnsNameCheck } | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const clean = $derived(name.trim().toLowerCase());
  const shape = $derived(!clean || /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(clean) ? null : 'Use letters, digits and hyphens, not at the start or end.');

  $effect(() => {
    const n = clean;
    clearTimeout(timer);
    if (!n || shape) return;
    timer = setTimeout(async () => {
      try {
        const q = new URLSearchParams({ name: n, ...(except ? { except } : {}) });
        const result = await api.get<DnsNameCheck>(`/dns/check?${q}`);
        check = { for: n, result };
      } catch {
        check = null;
      }
    }, 300);
    return () => clearTimeout(timer);
  });

  const pending = $derived(!!clean && !shape && check?.for !== clean);
  const taken = $derived(check?.for === clean && !check.result.available ? (check.result.reason ?? 'Already taken.') : null);
  $effect(() => {
    valid = !clean || (!shape && !taken && !pending);
  });

  const host = $derived(`${clean || 'name'}.${info.zone}`);
  const address = $derived(srv || !port ? host : `${host}:${port}`);
</script>

<div class="dn">
  <Input
    bind:value={name}
    label="Address"
    optional
    mono
    placeholder="survival"
    autocomplete="off"
    spellcheck={false}
    suffix={`.${info.zone}`}
    error={shape ?? taken ?? error ?? undefined}
  />
  <p class="dn-say" aria-live="polite">
    {#if !clean}
      Without a name players join with the IP address.
    {:else if pending}
      <span class="dn-dot is-wait" aria-hidden="true"></span>Checking {host}…
    {:else if !shape && !taken}
      <span class="dn-dot is-ok" aria-hidden="true"><Icon name="check" size={10} /></span>Players join at <strong class="u-mono">{address}</strong>{srv ? ', no port needed' : ''}.
    {/if}
  </p>
  {#if info.public && clean}
    <Switch
      label="Reachable from the internet"
      description="Also publish the name on Cloudflare (DNS only, not proxied). Forward the game port on your router."
      checked={isPublic}
      onchange={(v) => (isPublic = v)}
    />
  {/if}
</div>

<style>
  .dn { display: flex; flex-direction: column; gap: var(--space-2); }
  .dn-say { display: flex; align-items: center; gap: 8px; min-height: 20px; margin: 0; font-size: 13px; line-height: 20px; color: var(--ink-muted); }
  .dn-say strong { color: var(--ink); font-weight: 500; }
  .dn-dot { display: grid; place-items: center; flex: none; width: 16px; height: 16px; border-radius: 50%; }
  .dn-dot.is-ok { background: var(--success); color: var(--bg-000); animation: dn-pop 260ms cubic-bezier(0.34, 1.6, 0.64, 1) both; }
  .dn-dot.is-wait { box-shadow: inset 0 0 0 1.5px var(--line-strong); border-top: 1.5px solid var(--ink); animation: dn-spin 700ms linear infinite; }
  @keyframes dn-pop { from { scale: 0.4; opacity: 0; } }
  @keyframes dn-spin { to { rotate: 360deg; } }
  @media (prefers-reduced-motion: reduce) { .dn-dot { animation: none !important; } }
</style>
