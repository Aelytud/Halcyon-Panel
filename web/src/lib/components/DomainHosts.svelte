<script lang="ts">
  /*
   * Which hostnames servers may take under a domain, written the way DNS writes them:
   * *.example.com, the apex example.com, and the reserved ones that nobody gets.
   */
  import { Button, Icon, Input, Switch } from '@aelytud/kronos-ui';

  interface Props {
    zone: string;
    apex?: boolean;
    /** Relative to the zone. */
    reserved?: string[];
  }
  let { zone, apex = $bindable(false), reserved = $bindable([]) }: Props = $props();

  let draft = $state('');
  /** "www", "www.example.com" and "*.www.example.com" all mean "www". */
  const name = $derived.by(() => {
    const full = draft.trim().toLowerCase().replace(/\.+$/, '').replace(/^\*\./, '');
    return full.endsWith(`.${zone}`) ? full.slice(0, -zone.length - 1) : full;
  });
  const problem = $derived.by(() => {
    if (!name) return undefined;
    if (name === zone) return 'Turn the apex off above instead.';
    if (!name.split('.').every((l) => /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(l))) return 'Use letters, digits, hyphens and dots.';
    return reserved.includes(name) ? 'Already reserved.' : undefined;
  });
  function add(): void {
    if (!name || problem) return;
    reserved = [...reserved, name].sort();
    draft = '';
  }
</script>

<div class="dh">
  <h3>Hostnames</h3>
  <ul>
    <li><span class="dh-text"><b><i>*</i>.{zone}</b><span>Any subdomain</span></span><span class="dh-state">Allowed</span></li>
    <li class={{ 'is-off': !apex }}>
      <span class="dh-text"><b>{zone}</b><span>Apex domain, for one server</span></span>
      <Switch hideLabel label="Allow the apex domain {zone}" checked={apex} onchange={(v) => (apex = v)} />
    </li>
    {#each reserved as r (r)}
      <li class="is-off">
        <span class="dh-text"><b><i>{r}</i>.{zone}</b><span>Reserved, with everything below it</span></span>
        <button type="button" aria-label="Release {r}.{zone}" title="Release" onclick={() => (reserved = reserved.filter((x) => x !== r))}><Icon name="x" size={14} /></button>
      </li>
    {/each}
  </ul>
  <form onsubmit={(e) => { e.preventDefault(); add(); }}>
    <Input bind:value={draft} label="Reserve a subdomain" optional mono placeholder="www" suffix={`.${zone}`} autocomplete="off" spellcheck={false} error={problem} />
    <Button type="submit" icon="plus" disabled={!name || Boolean(problem)}>Reserve</Button>
  </form>
</div>

<style>
  h3 { margin: 0 0 var(--space-1); font-size: 13px; line-height: 20px; font-weight: 600; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); min-height: 52px; border-bottom: 1px solid var(--line); }
  .dh-text { display: flex; flex-direction: column; min-width: 0; font-size: 13px; line-height: 18px; color: var(--ink-muted); }
  b { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-family: var(--font-mono); font-size: 14px; line-height: 20px; font-weight: 500; color: var(--ink); }
  i { font-style: normal; color: var(--accent); }
  .is-off b, .is-off i { color: var(--ink-muted); }
  .dh-state { font-size: 13px; color: var(--ink-muted); }
  button { display: grid; place-items: center; flex: none; width: 32px; height: 32px; padding: 0; border: 0; border-radius: var(--radius-md); background: none; color: var(--ink-muted); cursor: pointer; }
  button:hover { background: var(--hover); color: var(--ink); }
  button:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  form { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: end; gap: var(--space-2); margin-top: var(--space-3); }
  form:has(:global([aria-invalid='true'])) { align-items: center; }
</style>
