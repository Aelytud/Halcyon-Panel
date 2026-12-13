// What players call a template, and which kind of picture suits it. Pictures are drawn by
// GameArt (our own illustrations, no game artwork), varied per server so two Minecraft
// servers do not look the same.

export type Scene = 'blocks' | 'fjord' | 'industry' | 'desert' | 'night';

interface Game {
  name: string;
  scene: Scene;
}

const GAMES: Record<string, Game> = {
  paper: { name: 'Minecraft', scene: 'blocks' },
  purpur: { name: 'Minecraft', scene: 'blocks' },
  spigot: { name: 'Minecraft', scene: 'blocks' },
  fabric: { name: 'Minecraft', scene: 'blocks' },
  forge: { name: 'Minecraft', scene: 'blocks' },
  vanilla: { name: 'Minecraft', scene: 'blocks' },
  minecraft: { name: 'Minecraft', scene: 'blocks' },
  bedrock: { name: 'Minecraft Bedrock', scene: 'blocks' },
  valheim: { name: 'Valheim', scene: 'fjord' },
  enshrouded: { name: 'Enshrouded', scene: 'fjord' },
  factorio: { name: 'Factorio', scene: 'industry' },
  satisfactory: { name: 'Satisfactory', scene: 'industry' },
  cs2: { name: 'Counter-Strike 2', scene: 'desert' },
  csgo: { name: 'Counter-Strike', scene: 'desert' },
  rust: { name: 'Rust', scene: 'desert' },
  arma3: { name: 'Arma 3', scene: 'desert' },
  terraria: { name: 'Terraria', scene: 'night' }
};

export function gameOf(templateSlug: string): Game {
  const key = templateSlug.toLowerCase().replace(/[^a-z0-9]/g, '');
  const hit = GAMES[key] ?? Object.entries(GAMES).find(([k]) => key.startsWith(k))?.[1];
  return hit ?? { name: templateSlug.replace(/[-_]/g, ' ').replace(/^\w/, (c) => c.toUpperCase()), scene: 'night' };
}

/** A small deterministic random source, so a server keeps its picture. */
export function seeded(seed: string): () => number {
  let h = 2166136261;
  for (const c of seed) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  return () => {
    h = Math.imul(h ^ (h >>> 15), 2246822507);
    h = Math.imul(h ^ (h >>> 13), 3266489909);
    h ^= h >>> 16;
    return (h >>> 0) / 4294967296;
  };
}

export const hsl = (h: number, s: number, l: number, a = 1) => `hsl(${h} ${s}% ${l}% / ${a})`;
