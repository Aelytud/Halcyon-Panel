import { test } from 'node:test';
import assert from 'node:assert/strict';
import { nameProblem, playerCount } from '../src/lib/players.ts';

test('names Minecraft knows pass, anything else is explained', () => {
  for (const good of ['Alex', 'a_1', 'Sixteen_Letters_', '.Bedrock_Player']) assert.equal(nameProblem(good), null, good);
  for (const bad of ['', '.', '@a', 'two words', 'Seventeen_Letters', 'Zoë', 'Alex\nop']) assert.ok(nameProblem(bad), bad);
});

test('one player is not players', () => {
  assert.deepEqual([0, 1, 2].map(playerCount), ['0 players', '1 player', '2 players']);
});
