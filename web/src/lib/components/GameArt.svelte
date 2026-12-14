<script lang="ts">
  /*
   * A cover picture for a server: the game's own banner (`art`, from static/images/games;
   * the hero uses the wide version without logo). Games without one get a landscape photo
   * that suits their kind of game (Unsplash, see static/images/CREDITS.md), picked by the seed.
   * Use `dim` for stopped servers and `large` for the hero.
   */
  import { seeded, steamArt, type Scene } from '$lib/games.js';

  interface Props {
    scene: Scene;
    seed: string;
    /** The game's banner name, see `Game.art`. */
    art?: string;
    /** Steam app id: the official banner from Steam's CDN when no rt is shipped. */
    steam?: number;
    dim?: boolean;
    large?: boolean;
    /** Extra label for screen readers; the picture is decorative by default. */
    label?: string;
  }
  let { scene, seed, art, steam, dim = false, large = false, label }: Props = $props();
  let artFailed = $state(false);
  let steamFailed = $state(false);

  const PER_SCENE = 2;
  const file = $derived(`/images/${scene}-${1 + Math.floor(seeded(`${scene}:${seed}`)() * PER_SCENE)}`);
</script>

{#if art && !artFailed}
<img
  class="ga"
  class:is-dim={dim}
  src={`/images/games/${art}${large ? '-hero' : ''}.jpg`}
  alt={label ?? ''}
  loading={large ? 'eager' : 'lazy'}
  decoding="async"
  onerror={() => (artFailed = true)}
/>
{:else if steam && !steamFailed}
<img
  class="ga"
  class:is-dim={dim}
  src={steamArt(steam, large)}
  alt={label ?? ''}
  loading={large ? 'eager' : 'lazy'}
  decoding="async"
  referrerpolicy="no-referrer"
  onerror={() => (steamFailed = true)}
/>
{:else}
<img
  class="ga"
  class:is-dim={dim}
  src={large ? `${file}.jpg` : `${file}-sm.jpg`}
  srcset={`${file}-sm.jpg 640w, ${file}.jpg 1600w`}
  sizes={large ? '100vw' : '320px'}
  alt={label ?? ''}
  loading={large ? 'eager' : 'lazy'}
  decoding="async"
/>
{/if}

<style>
  .ga { display: block; width: 100%; height: 100%; object-fit: cover; background: var(--bg-200); }
  .ga.is-dim { filter: grayscale(0.85) brightness(0.8); }
</style>
