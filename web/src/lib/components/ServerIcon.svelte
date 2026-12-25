<script lang="ts">
  import type { Server } from '$lib/types/halcyon.js';
  import { gameOf, seeded } from '$lib/games.js';
  import GameArt from './GameArt.svelte';

  let { server }: { server: Server } = $props();
  const game = $derived(gameOf(server.templateSlug));
  const art = $derived(game.art === 'minecraft' ? 'minecraft-' + (1 + Math.floor(seeded('icon:' + server.id)() * 4)) : game.icon ?? game.art);
  const src = $derived(server.iconRevision ? `/api/v1/servers/${server.id}/icon?v=${server.iconRevision}` : art ? `/images/icons/${art}.webp` : '');
  let failed = $state('');
</script>

{#if src && failed !== src}
  <img {src} alt={game.name} onerror={() => (failed = src)} />
{:else}
  <GameArt name={game.name} scene={game.scene} art={game.art} steam={game.steam} seed={server.id} />
{/if}

<style>
  img { display: block; width: 100%; height: 100%; object-fit: cover; }
</style>
