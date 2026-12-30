/** One piece of a Minecraft description in one look. */
export interface MotdPart {
  text: string;
  color?: string;
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
}

const COLORS: Record<string, string> = {
  0: '#000000', 1: '#0000AA', 2: '#00AA00', 3: '#00AAAA', 4: '#AA0000', 5: '#AA00AA', 6: '#FFAA00', 7: '#AAAAAA',
  8: '#555555', 9: '#5555FF', a: '#55FF55', b: '#55FFFF', c: '#FF5555', d: '#FF55FF', e: '#FFFF55', f: '#FFFFFF'
};

/** Splits at the `§` codes of the game; every line starts plain. */
export function motdLines(text: string): MotdPart[][] {
  return text.split('\n').map((line) => {
    const parts: MotdPart[] = [];
    let look: Omit<MotdPart, 'text'> = {};
    const [first, ...rest] = line.split('§');
    if (first) parts.push({ text: first });
    for (const piece of rest) {
      const code = piece.charAt(0).toLowerCase();
      if (COLORS[code]) look = { color: COLORS[code] };
      else if (code === 'l') look = { ...look, bold: true };
      else if (code === 'o') look = { ...look, italic: true };
      else if (code === 'n') look = { ...look, underline: true };
      else if (code === 'm') look = { ...look, strike: true };
      else if (code === 'r') look = {};
      if (piece.length > 1) parts.push({ text: piece.slice(1), ...look });
    }
    return parts;
  });
}
