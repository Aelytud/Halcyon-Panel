import assert from 'node:assert/strict';
import { test } from 'node:test';
import { motdLines } from '../src/lib/motd.ts';

test('colors, looks and lines', () => {
  assert.deepEqual(motdLines('Hi §6§lGold§r end\n§aline'), [
    [{ text: 'Hi ' }, { text: 'Gold', color: '#FFAA00', bold: true }, { text: ' end' }],
    [{ text: 'line', color: '#55FF55' }]
  ]);
});

test('a color ends the look before it, odd codes do no harm', () => {
  assert.deepEqual(motdLines('§la§cb§'), [[{ text: 'a', bold: true }, { text: 'b', color: '#FF5555' }]]);
  assert.deepEqual(motdLines(''), [[]]);
});
