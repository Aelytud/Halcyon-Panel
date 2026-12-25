<script lang="ts">
  /*
   * Multi-domain server address picker: select a connected domain (defaulting to the panel's
   * default zone like `halcyon.andefy.com`), enter a subdomain (or leave blank for root/apex
   * domains when allowed), verify live availability, and show the exact player join address
   * with the server's fixed external port — never exposing internal cluster IPs.
   */
  import { Icon, Input, Select, Switch, Reveal } from '@aelytud/kronos-ui';
  import { api } from '$lib/api/client.js';
  import type { DnsDomain, DnsInfo, DnsNameCheck } from '$lib/types/halcyon.js';

  interface Props {
    info: DnsInfo;
    domainId?: string;
    name?: string;
    isPublic?: boolean;
    /** Server being edited: its current FQDN is not "taken". */
    except?: string | null;
    /** Game looks up SRV records, so the port is never needed. */
    srv?: boolean;
    port?: number | null;
    /** True when valid and available. */
    valid?: boolean;
    allowClear?: boolean;
    error?: string;
  }
  let {
    info,
    domainId = $bindable(''),
    name = $bindable(''),
    isPublic = $bindable(false),
    except = null,
    srv = false,
    port = null,
    valid = $bindable(true),
    allowClear = false,
    error
  }: Props = $props();

  let check = $state<{ key: string; result: DnsNameCheck } | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const domains = $derived<DnsDomain[]>(info.domains ?? []);
  $effect(() => {
    if (!domainId && domains.length) {
      domainId = info.defaultDomainId || domains[0]!.id;
    }
  });

  const activeDomain = $derived(domains.find((d) => d.id === domainId) ?? domains[0] ?? null);
  const activeZone = $derived(activeDomain?.zone ?? info.zone);
  const apexAllowed = $derived(Boolean(activeDomain?.allowApex && activeDomain?.canUseApex));

  const clean = $derived(name.trim().toLowerCase().replace(/\.+$/, ''));
  const hasDomains = $derived(domains.length > 0);
  const wantsCheck = $derived(hasDomains ? (Boolean(clean) || apexAllowed) : Boolean(clean));

  const shape = $derived.by(() => {
    if (!clean) {
      if (hasDomains && apexAllowed) return null;
      if (hasDomains && !allowClear) return 'Enter a name.';
      return null;
    }
    if (hasDomains) {
      return /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*$/.test(clean)
        ? null
        : 'Use letters, digits, hyphens and dots.';
    }
    return /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(clean)
      ? null
      : 'Use letters, digits and hyphens, not at the start or end.';
  });

  const checkKey = $derived(`${domainId}:${clean}`);

  $effect(() => {
    const key = checkKey;
    const sub = clean;
    const did = domainId;
    clearTimeout(timer);
    if (!wantsCheck || shape) return;
    timer = setTimeout(async () => {
      try {
        const q = new URLSearchParams({
          subdomain: sub,
          ...(did ? { domainId: did } : {}),
          ...(except ? { except } : {})
        });
        const result = await api.get<DnsNameCheck>(`/dns/check?${q}`);
        check = { key, result };
      } catch {
        // The check itself failed: saving decides, a name must not stay "checking" for good.
        check = { key, result: { available: true } };
      }
    }, 260);
    return () => clearTimeout(timer);
  });

  const pending = $derived(wantsCheck && !shape && check?.key !== checkKey);
  const taken = $derived(
    check?.key === checkKey && !check.result.available
      ? (check.result.reason ?? 'Unavailable.')
      : null
  );

  $effect(() => {
    if (!clean && !apexAllowed && !allowClear) {
      valid = false;
    } else {
      valid = !shape && !taken && !pending;
    }
  });

  const fqdn = $derived(
    clean ? `${clean}.${activeZone}` : apexAllowed ? activeZone : `name.${activeZone}`
  );
  const address = $derived(srv || !port ? fqdn : `${fqdn}:${port}`);
</script>

<div class="dn">
  {#if domains.length > 0}
    <div class="dn-grid">
      <Input
        bind:value={name}
        label="Subdomain"
        optional={apexAllowed}
        mono
        placeholder={apexAllowed ? 'Empty for the apex' : 'survival'}
        autocomplete="off"
        spellcheck={false}
        error={shape ?? taken ?? error ?? undefined}
      />
      <Select
        bind:value={domainId}
        label="Domain"
        options={domains.map((d) => ({
          value: d.id,
          label: `${d.zone}${d.isDefault ? ' (default)' : ''}`
        }))}
      />
    </div>
  {:else}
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
  {/if}

  {#if activeDomain && (apexAllowed || activeDomain.reservedNames.length > 0)}
    <p class="dn-rule">
      <span class="u-mono">*.{activeZone}</span>{#if apexAllowed}{' or '}<span class="u-mono">{activeZone}</span>{/if}{#if activeDomain.reservedNames.length > 0}, except <span class="u-mono">{activeDomain.reservedNames.join(', ')}</span>{/if}
    </p>
  {/if}

  <p class="dn-say" aria-live="polite">
    {#if !clean && !apexAllowed}
      <span>The name players type, under <strong class="u-mono">{activeZone}</strong>.</span>
    {:else if pending}
      <span class="dn-dot is-wait" aria-hidden="true"></span>Checking {fqdn}…
    {:else if !shape && !taken}
      <span class="dn-dot is-ok" aria-hidden="true"><Icon name="check" size={10} /></span><span>Players join at <strong class="u-mono">{address}</strong>{srv ? ', without a port' : ''}.</span>
    {/if}
  </p>

  <Reveal when={info.public && (activeDomain?.publicEnabled ?? true) && (clean || apexAllowed)}>
    <Switch
      label="Reachable from the internet"
      description="Otherwise the name only works in the home network."
      checked={isPublic}
      onchange={(v) => (isPublic = v)}
    />
  </Reveal>
</div>

<style>
  .dn { display: flex; flex-direction: column; gap: var(--space-2); }
  .dn-grid { display: grid; grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr); gap: var(--space-3); }
  .dn-rule { margin: 0; font-size: 13px; line-height: 20px; color: var(--ink-muted); overflow-wrap: anywhere; }
  .dn-say { display: flex; align-items: center; gap: var(--space-2); min-height: 20px; margin: 0; font-size: 13px; line-height: 20px; color: var(--ink-muted); }
  .dn-say strong { color: var(--ink); font-weight: 500; }
  .dn-dot { display: grid; place-items: center; flex: none; width: 16px; height: 16px; border-radius: 50%; }
  .dn-dot.is-ok { background: var(--success); color: var(--bg-000); animation: dn-pop 260ms cubic-bezier(0.34, 1.6, 0.64, 1) both; }
  .dn-dot.is-wait { box-shadow: inset 0 0 0 1.5px var(--line-strong); border-top: 1.5px solid var(--ink); animation: dn-spin 700ms linear infinite; }
  @keyframes dn-pop { from { scale: 0.4; opacity: 0; } }
  @keyframes dn-spin { to { rotate: 360deg; } }
  @media (max-width: 640px) { .dn-grid { grid-template-columns: 1fr; } }
  @media (prefers-reduced-motion: reduce) { .dn-dot { animation: none !important; } }
</style>
