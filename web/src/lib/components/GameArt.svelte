<script lang="ts">
  /*
   * A cover picture for a server: the game's own banner (`art`, from static/images/games;
   * the hero uses the wide version without logo), else the official banner from Steam.
   * Games without either (most imported eggs) get a banner drawn here: a sky in the game's
   * own colour, a sun, stars and three mountain ridges, and the game's initials. Everything
   * derives from the game's name, so one game always looks the same and no two look alike.
   * Use `dim` for stopped servers and `large` for the hero.
   */
  import { seeded, steamArt, type Scene } from '$lib/games.js';

  interface Props {
    scene: Scene;
    seed: string;
    /** The game's name; it picks the drawn banner's colours and initials. */
    name?: string;
    /** The game's banner name, see `Game.art`. */
    art?: string;
    /** Steam app id: the official banner from Steam's CDN when no art is shipped. */
    steam?: number;
    dim?: boolean;
    large?: boolean;
    /** Extra label for screen readers; the picture is decorative by default. */
    label?: string;
  }
  let { scene, seed, name, art, steam, dim = false, large = false, label }: Props = $props();
  let artFailed = $state(false);
  let steamFailed = $state(false);

  const W = 1600;
  const H = 900;

  /** Colour per scene, nudged per game so two "night" games still differ. */
  const SCENE_HUE: Record<Scene, number> = { blocks: 135, fjord: 200, industry: 28, desert: 38, night: 255 };

  const drawn = $derived.by(() => {
    const key = (name || seed).toLowerCase();
    const rnd = seeded(`banner:${key}`);
    const hue = Math.round((SCENE_HUE[scene] + (rnd() - 0.5) * 70 + 360) % 360);
    const sunX = 0.2 + rnd() * 0.6;
    const sunY = 0.28 + rnd() * 0.16;
    const stars = Array.from({ length: 46 }, () => ({
      x: rnd() * W,
      y: rnd() * H * 0.55,
      r: 0.8 + rnd() * 1.8,
      o: 0.25 + rnd() * 0.6
    }));
    // Three ridges, far to near: a random walk with a little smoothing.
    const ridges = [0.52, 0.64, 0.78].map((base, layer) => {
      const steps = 14 + layer * 4;
      const amp = H * (0.16 - layer * 0.035);
      let y = base * H;
      const pts: string[] = [];
      for (let i = 0; i <= steps; i++) {
        y = Math.min(H * 0.92, Math.max(H * 0.3, y + (rnd() - 0.5) * amp));
        pts.push(`${Math.round((i / steps) * W)},${Math.round(y)}`);
      }
      return `M0,${H} L${pts.join(' L')} L${W},${H} Z`;
    });
    const words = (name || seed).replace(/[^\p{L}\p{N} ]/gu, ' ').trim().split(/\s+/);
    const initials = (words.length > 1 ? words[0]![0]! + words[1]![0]! : (words[0] ?? '?').slice(0, 2)).toUpperCase();
    return { hue, sunX: sunX * W, sunY: sunY * H, stars, ridges, initials, id: `ga-${Math.round(rnd() * 1e9).toString(36)}` };
  });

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
{@const d = drawn}
<svg
  class="ga ga-drawn"
  class:is-dim={dim}
  viewBox="0 0 {W} {H}"
  preserveAspectRatio="xMidYMid slice"
  role={label ? 'img' : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : 'true'}
>
  <defs>
    <linearGradient id="{d.id}-sky" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="hsl({d.hue} 50% 16%)" />
      <stop offset="0.55" stop-color="hsl({(d.hue + 25) % 360} 60% 36%)" />
      <stop offset="1" stop-color="hsl({(d.hue + 50) % 360} 75% 60%)" />
    </linearGradient>
    <radialGradient id="{d.id}-sun">
      <stop offset="0" stop-color="hsl({(d.hue + 60) % 360} 95% 82%)" stop-opacity="0.95" />
      <stop offset="0.18" stop-color="hsl({(d.hue + 55) % 360} 90% 70%)" stop-opacity="0.75" />
      <stop offset="1" stop-color="hsl({(d.hue + 40) % 360} 80% 50%)" stop-opacity="0" />
    </radialGradient>
    <linearGradient id="{d.id}-fade" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0.6" stop-color="black" stop-opacity="0" />
      <stop offset="1" stop-color="black" stop-opacity="0.45" />
    </linearGradient>
  </defs>
  <rect width={W} height={H} fill="url(#{d.id}-sky)" />
  {#each d.stars as s, i (i)}
    <circle cx={s.x} cy={s.y} r={s.r} fill="white" opacity={s.o} class="ga-star" style:animation-delay="{(i % 9) * 0.7}s" />
  {/each}
  <circle cx={d.sunX} cy={d.sunY} r="420" fill="url(#{d.id}-sun)" />
  <circle cx={d.sunX} cy={d.sunY} r="92" fill="hsl({(d.hue + 60) % 360} 100% 88%)" opacity="0.9" />
  <text
    x={W - 70}
    y={H * 0.5}
    text-anchor="end"
    font-size="360"
    font-weight="800"
    letter-spacing="-12"
    fill="white"
    opacity="0.18"
    font-family="var(--font-sans, system-ui, sans-serif)">{d.initials}</text>
  {#each d.ridges as path, i (i)}
    <path d={path} fill="hsl({(d.hue + 340 + 10 * i) % 360} {42 - i * 8}% {30 - i * 9}%)" />
  {/each}
  <rect width={W} height={H} fill="url(#{d.id}-fade)" />
</svg>
{/if}

<style>
  .ga { display: block; width: 100%; height: 100%; object-fit: cover; background: var(--bg-200); }
  .ga.is-dim { filter: grayscale(0.85) brightness(0.8); }
  .ga-drawn :global(.ga-star) { animation: ga-twinkle 4.5s ease-in-out infinite alternate; }
  @keyframes ga-twinkle { from { opacity: 0.15; } }
  @media (prefers-reduced-motion: reduce) { .ga-drawn :global(.ga-star) { animation: none; } }
</style>
