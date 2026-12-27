// What players call a template, and which picture suits it. GameArt shows the game's own
// banner from Steam's CDN when the game is on Steam (loaded from Steam, not shipped with
// Halcyon), and otherwise draws one in the colours of the scene.

export type Scene = 'blocks' | 'fjord' | 'industry' | 'desert' | 'night';

interface Game {
  name: string;
  scene: Scene;
  /** Steam app id: without a shipped banner, the official one loads from Steam's CDN. */
  steam?: number;
  icon?: string;
  /** Name of the game's own banner in static/images/games (`{art}.jpg`, `{art}-hero.jpg`). */
  art?: string;
}

const GAMES: Record<string, Game> = {
  paper: { name: 'Minecraft', scene: 'blocks', art: 'minecraft' },
  purpur: { name: 'Minecraft', scene: 'blocks', art: 'minecraft' },
  spigot: { name: 'Minecraft', scene: 'blocks', art: 'minecraft' },
  fabric: { name: 'Minecraft', scene: 'blocks', art: 'minecraft' },
  forge: { name: 'Minecraft', scene: 'blocks', art: 'minecraft' },
  vanilla: { name: 'Minecraft', scene: 'blocks', art: 'minecraft' },
  minecraft: { name: 'Minecraft', scene: 'blocks', art: 'minecraft' },
  bedrock: { name: 'Minecraft Bedrock', scene: 'blocks', art: 'minecraft' },
  valheim: { name: 'Valheim', scene: 'fjord', art: 'valheim' },
  enshrouded: { name: 'Enshrouded', scene: 'fjord', art: 'enshrouded' },
  factorio: { name: 'Factorio', scene: 'industry', art: 'factorio' },
  satisfactory: { name: 'Satisfactory', scene: 'industry', art: 'satisfactory' },
  cs2: { name: 'Counter-Strike 2', scene: 'desert', art: 'cs2' },
  csgo: { name: 'Counter-Strike', scene: 'desert', art: 'cs2' },
  rust: { name: 'Rust', scene: 'desert', art: 'rust' },
  arma3: { name: 'Arma 3', scene: 'desert', art: 'arma3' },
  terraria: { name: 'Terraria', scene: 'night', art: 'terraria' },
  '7dtd': { name: '7 Days to Die', scene: 'night', steam: 251570, icon: '7dtd' },
  sdtd: { name: '7 Days to Die', scene: 'night', steam: 251570, icon: '7dtd' },
  palworld: { name: 'Palworld', scene: 'fjord', steam: 1623730, icon: 'palworld' },
  projectzomboid: { name: 'Project Zomboid', scene: 'night', steam: 108600, icon: 'projectzomboid' },
  zomboid: { name: 'Project Zomboid', scene: 'night', steam: 108600, icon: 'projectzomboid' },
  garrysmod: { name: "Garry's Mod", scene: 'industry', steam: 4000, icon: 'gmod' },
  gmod: { name: "Garry's Mod", scene: 'industry', steam: 4000, icon: 'gmod' },
  vrising: { name: 'V Rising', scene: 'night', steam: 1604030, icon: 'vrising' },
  corekeeper: { name: 'Core Keeper', scene: 'night', steam: 1621690, icon: 'corekeeper' },
  ark: { name: 'ARK: Survival Evolved', scene: 'fjord', steam: 346110, icon: 'ark' },
  conanexiles: { name: 'Conan Exiles', scene: 'desert', steam: 440900, icon: 'conanexiles' },
  dontstarve: { name: "Don't Starve Together", scene: 'night', steam: 322330, icon: 'dontstarve' },
  soulmask: { name: 'Soulmask', scene: 'fjord', steam: 2646460, icon: 'soulmask' },
  beammp: { name: 'BeamNG.drive', scene: 'desert', steam: 284160, icon: 'beamng' },
  beamng: { name: 'BeamNG.drive', scene: 'desert', steam: 284160, icon: 'beamng' }
};

export function gameOf(templateSlug: string): Game {
  const key = templateSlug.toLowerCase().replace(/[^a-z0-9]/g, '');
  const hit = GAMES[key] ?? Object.entries(GAMES).find(([k]) => key.startsWith(k))?.[1];
  // Imported eggs: "egg-abiotic-factor" -> "Abiotic Factor".
  const bare = templateSlug.replace(/^(egg|ptero|pterodactyl|pelican)[-_]/i, '');
  return hit ?? { name: bare.replace(/[-_]+/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase()), scene: 'night' };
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

/** The official Steam banner: the wide library hero (no logo) or the store header (with logo). */
export function steamArt(appId: number, large: boolean): string {
  return `https://cdn.akamai.steamstatic.com/steam/apps/${appId}/${large ? 'library_hero' : 'header'}.jpg`;
}
