<script lang="ts">
  /*
   * The top of a server's page: the picture of its game (or its own banner), the game's cover as
   * its icon, the name, and the state as large as the facts around it. Behind the whole page runs
   * a faint ASCII field that suits the game.
   */
  import type { Snippet } from 'svelte';
  import { AsciiLayer, CopyValue, Icon, type AsciiStyleId } from '@aelytud/kronos-ui';
  import GameArt from './GameArt.svelte';
  import { gameOf, steamArt, type Scene } from '$lib/games.js';
  import { STATUS_WORD, formatUptime, isTransitioning, type Server } from '$lib/types/halcyon.js';

  interface Props {
    server: Server;
    address?: string | null;
    startedAt?: string | null;
    actions?: Snippet;
  }
  let { server, address, startedAt, actions }: Props = $props();

  const game = $derived(gameOf(server.templateSlug));
  const banner = $derived.by(() => {
    try {
      const own = localStorage.getItem('halcyon:banner:' + server.id);
      if (own) return own;
    } catch {
      // Storage disabled
    }
    return server.bannerRevision ? `/api/v1/servers/${server.id}/banner?v=${server.bannerRevision}` : null;
  });
  const cover = $derived(game.art ? `/images/games/${game.art}.jpg` : game.steam ? steamArt(game.steam, false) : null);
  let coverFailed = $state(false);

  const FIELD: Record<Scene, AsciiStyleId> = { blocks: 'hill', fjord: 'wind', industry: 'contours', desert: 'sand', night: 'constellation' };
</script>

<div class="sb-field" aria-hidden="true"><AsciiLayer variant={FIELD[game.scene]} strength={0.18} speed={0.5} /></div>

<div class="sb">
  <div class="sb-art">
    {#if banner}<img src={banner} alt="" />{:else}<GameArt name={game.name} scene={game.scene} art={game.art} steam={game.steam} seed={server.id} dim={server.status === 'stopped'} large />{/if}
  </div>
  <div class="sb-main">
    <span class="sb-cover" class:is-plain={!cover || coverFailed} title={game.name}>
      {#if cover && !coverFailed}<img src={cover} alt={game.name} referrerpolicy="no-referrer" onerror={() => (coverFailed = true)} />{:else}<Icon name="server" size={28} />{/if}
    </span>
    <div class="sb-text">
      <h1>{server.name}</h1>
      <p>
        <strong data-s={server.status} aria-live="polite">{STATUS_WORD[server.status] ?? server.status}{isTransitioning(server.status) ? '…' : ''}</strong>
        <span>{game.name}</span>
        {#if server.activeNode || server.preferredNode}<span>on {server.activeNode || server.preferredNode}</span>{/if}
        {#if startedAt && server.status === 'running'}<span>up {formatUptime(startedAt)}</span>{/if}
      </p>
    </div>
  </div>
  <div class="sb-foot">
    {#if address}<div class="sb-addr"><CopyValue value={address} label="Copy server address" /></div>{/if}
    {#if actions}<div class="sb-acts">{@render actions()}</div>{/if}
  </div>
</div>

<style>
  .sb-field { position: absolute; inset: 0; z-index: -1; color: var(--ink); pointer-events: none; }
  .sb { position: relative; isolation: isolate; display: flex; flex-direction: column; justify-content: flex-end; gap: var(--space-5); min-height: 232px; margin: 0 var(--s-gutter); padding: var(--space-6); border-radius: 18px; overflow: hidden; color: white; }
  .sb::after { content: ''; position: absolute; inset: 0; border-radius: inherit; box-shadow: inset 0 0 0 1px var(--line-strong); pointer-events: none; }
  .sb-art { position: absolute; inset: 0; z-index: -1; background: black; }
  .sb-art img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .sb-art::after { content: ''; position: absolute; inset: 0; background: linear-gradient(90deg, rgb(0 0 0 / 0.6), transparent 60%), linear-gradient(0deg, rgb(0 0 0 / 0.82), rgb(0 0 0 / 0.36) 62%, rgb(0 0 0 / 0.2)); }
  .sb-main { display: flex; align-items: center; gap: var(--space-4); min-width: 0; }
  .sb-cover { flex: none; display: grid; place-items: center; width: 138px; height: 64px; border-radius: 10px; overflow: hidden; background: rgb(10 12 16 / 0.7); }
  .sb-cover.is-plain { width: 64px; }
  .sb-cover img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .sb-text { min-width: 0; }
  .sb h1 { margin: 0; font-size: 32px; line-height: 38px; font-weight: 650; letter-spacing: -0.025em; overflow-wrap: anywhere; }
  .sb p { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 var(--space-4); margin: 2px 0 0; font-size: 16px; line-height: 24px; color: rgb(255 255 255 / 0.86); }
  .sb strong { font-weight: 600; color: color-mix(in srgb, var(--success) 35%, white); }
  .sb strong[data-s='stopped'], .sb strong[data-s='unknown'] { color: white; }
  .sb strong[data-s='degraded'], .sb strong[data-s='starting'], .sb strong[data-s='stopping'] { color: color-mix(in srgb, var(--warning) 55%, white); }
  .sb strong[data-s='failed'] { color: color-mix(in srgb, var(--danger) 50%, white); }
  .sb-foot { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--space-3); }
  .sb-acts { display: flex; flex-wrap: wrap; gap: var(--space-2); margin-left: auto; }
  .sb-addr { min-width: 0; max-width: 100%; }
  .sb-addr :global(.u-copy) { height: 32px; max-width: min(100%, 460px); padding: 0 var(--space-1) 0 var(--space-3); border-radius: 8px; background: rgb(10 12 16 / 0.72); color: white; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.28); }
  .sb-addr :global(.u-copy-btn) { color: white; }
  .sb-acts :global(.u-btn:not(.u-btn-primary):not(.u-btn-danger)) { background: rgb(10 12 16 / 0.72); color: white; box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.28); }
  .sb-acts :global(.u-btn:not(.u-btn-primary):not(.u-btn-danger):hover:not(:disabled)) { background: rgb(10 12 16 / 0.92); }
  .sb-acts :global(.u-btn-danger) { background: rgb(10 12 16 / 0.72); color: color-mix(in srgb, var(--danger) 45%, white); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--danger) 60%, white); }
  @media (max-width: 640px) { .sb { padding: var(--space-4); } .sb-cover:not(.is-plain) { display: none; } .sb-cover.is-plain { width: 40px; height: 40px; border-radius: 8px; } .sb h1 { font-size: 24px; line-height: 30px; } }
</style>
