<script lang="ts">
  /*
   * A cover picture for a server: a small landscape drawn for its kind of game. Our own
   * illustration (no game artwork); the seed varies terrain, sky and time of day so every
   * server gets its own. Use `dim` for stopped servers.
   */
  import { hsl, seeded, type Scene } from '$lib/games.js';

  interface Props {
    scene: Scene;
    seed: string;
    dim?: boolean;
    /** Extra label for screen readers; the picture is decorative by default. */
    label?: string;
  }
  let { scene, seed, dim = false, label }: Props = $props();

  const W = 480;
  const H = 270;
  const uid = `ga-${Math.random().toString(36).slice(2, 8)}`;

  const art = $derived.by(() => {
    const r = seeded(`${scene}:${seed}`);
    const shift = Math.round(r() * 30 - 15);
    const stars = Array.from({ length: 40 }, () => ({ x: r() * W, y: r() * H * 0.55, s: 0.4 + r() * 1.2, o: 0.3 + r() * 0.7 }));

    /** A ridge line across the picture, as a closed path down to the bottom. */
    const ridge = (base: number, amp: number, step: number, jag = 0.5) => {
      let d = `M0 ${H} L0 ${base}`;
      let y = base;
      for (let x = 0; x <= W + step; x += step) {
        y = Math.max(base - amp, Math.min(base + amp * 0.4, y + (r() - jag) * amp * 0.7));
        d += ` L${x} ${y.toFixed(1)}`;
      }
      return `${d} L${W} ${H} Z`;
    };
    /** Stepped terrain made of square blocks. */
    const blocks = (base: number, size: number) => {
      const cols: { x: number; y: number }[] = [];
      let y = base;
      for (let x = 0; x < W; x += size) {
        y += Math.round(r() * 2 - 1) * size;
        y = Math.max(base - size * 3, Math.min(base + size * 2, y));
        cols.push({ x, y });
      }
      return cols;
    };

    if (scene === 'blocks') {
      const back = blocks(150, 20);
      const front = blocks(195, 24);
      const trees = front.filter(() => r() > 0.8).map((c) => ({ x: c.x, y: c.y }));
      const clouds = Array.from({ length: 4 }, () => ({ x: r() * W, y: 20 + r() * 60, w: 40 + r() * 60 }));
      return { kind: 'blocks' as const, sky: [hsl(205 + shift, 75, 62), hsl(195 + shift, 70, 84)], back, front, trees, clouds, sun: { x: 60 + r() * 340, y: 30 + r() * 30 } };
    }
    if (scene === 'fjord') {
      return {
        kind: 'fjord' as const,
        sky: [hsl(230 + shift, 45, 12), hsl(250 + shift, 35, 30)],
        aurora: hsl(150 + shift, 70, 55, 0.35),
        stars,
        far: ridge(150, 60, 18, 0.5),
        near: ridge(185, 70, 14, 0.5),
        moon: { x: 300 + r() * 120, y: 40 + r() * 30 }
      };
    }
    if (scene === 'industry') {
      const stacks = Array.from({ length: 7 }, (_, i) => ({ x: 20 + i * 66 + r() * 20, w: 20 + r() * 24, h: 50 + r() * 70, chimney: r() > 0.35 }));
      const smoke = stacks.filter((s) => s.chimney).flatMap((s) => Array.from({ length: 4 }, (_, k) => ({ x: s.x + 6 + k * 8 + r() * 6, y: H - 60 - s.h - k * 16, r: 6 + k * 4 })));
      return { kind: 'industry' as const, sky: [hsl(25 + shift, 70, 30), hsl(35 + shift, 80, 58)], stacks, smoke, ground: ridge(230, 6, 30, 0.5) };
    }
    if (scene === 'desert') {
      const houses = Array.from({ length: 9 }, (_, i) => ({ x: i * 54 + r() * 20, w: 30 + r() * 26, h: 24 + r() * 40, dome: r() > 0.7 }));
      return { kind: 'desert' as const, sky: [hsl(205 + shift, 50, 58), hsl(35 + shift, 70, 78)], houses, dunes: ridge(210, 22, 40, 0.5), dunes2: ridge(235, 16, 50, 0.5), sun: { x: 80 + r() * 320, y: 70 + r() * 30 } };
    }
    return { kind: 'night' as const, sky: [hsl(250 + shift, 50, 10), hsl(280 + shift, 40, 28)], stars, far: ridge(175, 30, 40, 0.5), near: ridge(205, 26, 34, 0.5) };
  });
</script>

<svg class="ga" class:is-dim={dim} viewBox="0 0 {W} {H}" preserveAspectRatio="xMidYMid slice" role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : 'true'}>
  <defs>
    <linearGradient id="{uid}-sky" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color={art.sky[0]} />
      <stop offset="1" stop-color={art.sky[1]} />
    </linearGradient>
  </defs>
  <rect width={W} height={H} fill="url(#{uid}-sky)" />

  {#if art.kind === 'blocks'}
    <rect x={art.sun.x} y={art.sun.y} width="34" height="34" fill={hsl(50, 100, 88)} />
    {#each art.clouds as c, i (i)}
      <rect x={c.x} y={c.y} width={c.w} height="12" fill={hsl(0, 0, 100, 0.85)} />
      <rect x={c.x + 10} y={c.y - 8} width={c.w * 0.5} height="10" fill={hsl(0, 0, 100, 0.85)} />
    {/each}
    {#each art.back as c, i (i)}
      <rect x={c.x} y={c.y} width="21" height={H - c.y} fill={hsl(130, 30, 52)} />
    {/each}
    {#each art.trees as t, i (i)}
      <rect x={t.x + 9} y={t.y - 30} width="6" height="30" fill={hsl(28, 45, 28)} />
      <rect x={t.x} y={t.y - 54} width="24" height="26" fill={hsl(120, 45, 26)} />
    {/each}
    {#each art.front as c, i (i)}
      <rect x={c.x} y={c.y} width="25" height="8" fill={hsl(105, 50, 38)} />
      <rect x={c.x} y={c.y + 8} width="25" height={H - c.y} fill={hsl(28, 40, 32)} />
      <rect x={c.x + 4} y={c.y + 22} width="6" height="6" fill={hsl(28, 30, 24)} />
    {/each}
  {:else if art.kind === 'fjord'}
    {#each art.stars as s, i (i)}<circle cx={s.x} cy={s.y} r={s.s} fill={hsl(0, 0, 100, s.o)} />{/each}
    <path d="M-20 90 C 80 40, 200 110, 300 60 S 460 40, 520 80 L520 110 C 420 80, 320 140, 200 110 S 40 90, -20 120 Z" fill={art.aurora} />
    <circle cx={art.moon.x} cy={art.moon.y} r="16" fill={hsl(45, 60, 90)} />
    <path d={art.far} fill={hsl(225, 30, 22)} />
    <path d={art.near} fill={hsl(225, 35, 12)} />
    <rect y="228" width={W} height="42" fill={hsl(220, 40, 16)} />
    <line x1="0" y1="236" x2={W} y2="236" stroke={hsl(150, 60, 60, 0.2)} />
    <line x1="60" y1="248" x2="400" y2="248" stroke={hsl(0, 0, 100, 0.08)} />
  {:else if art.kind === 'industry'}
    <circle cx="380" cy="70" r="36" fill={hsl(40, 90, 75, 0.6)} />
    {#each art.smoke as s, i (i)}<circle cx={s.x} cy={s.y} r={s.r} fill={hsl(30, 15, 70, 0.35)} />{/each}
    {#each art.stacks as s, i (i)}
      <rect x={s.x} y={H - 60 - s.h} width={s.w} height={s.h + 60} fill={hsl(20, 25, 16)} />
      {#if s.chimney}<rect x={s.x + 4} y={H - 60 - s.h - 26} width="7" height="26" fill={hsl(20, 25, 14)} />{/if}
      {#each [0, 1, 2] as k (k)}<rect x={s.x + 4} y={H - 50 - s.h + k * 18} width={s.w - 8} height="4" fill={hsl(40, 90, 60, 0.7)} />{/each}
    {/each}
    <path d={art.ground} fill={hsl(25, 20, 12)} />
    <rect y="238" width={W} height="5" fill={hsl(45, 80, 50, 0.8)} />
  {:else if art.kind === 'desert'}
    <circle cx={art.sun.x} cy={art.sun.y} r="26" fill={hsl(45, 100, 92)} />
    {#each art.houses as h, i (i)}
      <rect x={h.x} y={200 - h.h} width={h.w} height={h.h + 40} fill={hsl(32, 35, 62)} />
      {#if h.dome}<circle cx={h.x + h.w / 2} cy={200 - h.h} r={h.w / 2.6} fill={hsl(32, 35, 58)} />{/if}
      <rect x={h.x + 6} y={208 - h.h} width="6" height="8" fill={hsl(30, 30, 38)} />
    {/each}
    <path d={art.dunes} fill={hsl(36, 55, 66)} />
    <path d={art.dunes2} fill={hsl(34, 50, 56)} />
  {:else}
    {#each art.stars as s, i (i)}<circle cx={s.x} cy={s.y} r={s.s} fill={hsl(0, 0, 100, s.o)} />{/each}
    <path d={art.far} fill={hsl(260, 30, 22)} />
    <path d={art.near} fill={hsl(260, 35, 13)} />
  {/if}
</svg>

<style>
  .ga { display: block; width: 100%; height: 100%; transition: filter 240ms ease; }
  .ga.is-dim { filter: grayscale(0.85) brightness(0.8); }
</style>
