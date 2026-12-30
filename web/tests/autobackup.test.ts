import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cronOf, keepOf, planOf } from '../src/lib/autobackup.ts';

test('a plan survives the way to cron and back', () => {
  for (const plan of [{ days: [0, 1, 2, 3, 4, 5, 6], time: '04:00' }, { days: [0, 6], time: '22:30' }, { days: [1], time: '00:05' }]) {
    assert.deepEqual(planOf(cronOf(plan)), plan);
  }
  assert.equal(cronOf({ days: [0, 1, 2, 3, 4, 5, 6], time: '04:00' }), '0 4 * * *');
});

test('ranges and both Sundays are read, anything richer is left alone', () => {
  assert.deepEqual(planOf('0 4 * * 1-5')?.days, [1, 2, 3, 4, 5]);
  assert.deepEqual(planOf('0 4 * * 0,7')?.days, [0]);
  for (const cron of ['*/15 * * * *', '0 4,16 * * *', '0 4 1 * *', '0 * * * *', '61 4 * * *', '0 4 * * 5-1', '']) assert.equal(planOf(cron), null);
});

test('schedules from before keep 30', () => {
  assert.equal(keepOf({}), 30);
  assert.equal(keepOf({ keep: 7 }), 7);
});
