import type { PlayerListName } from './types/halcyon.js';

/** Why Minecraft cannot have a player of this name, or null. A dot in front marks players from Bedrock. */
export function nameProblem(name: string): string | null {
  return /^\.?[A-Za-z0-9_]{1,16}$/.test(name) ? null : `"${name}" is not a Minecraft name. Letters, digits and _ only, up to 16.`;
}

export const LIST_LABEL: Record<PlayerListName, string> = { whitelist: 'Whitelist', blacklist: 'Blacklist' };

export const playerCount = (n: number): string => `${n} ${n === 1 ? 'player' : 'players'}`;
