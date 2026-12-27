import { test } from 'node:test';
import assert from 'node:assert/strict';
import { canRunNow, fit, isLimited, quotaOf, roomOf, tooBig } from '../src/lib/quota.ts';
import type { PrincipalQuotaRecord, Server } from '../src/lib/types/halcyon.ts';

const quota = (usage = {}): PrincipalQuotaRecord => ({
  principalType: 'user', principalId: 'me', principalName: 'me', cpuMillicores: 2000, memoryMib: 4096, storageGi: 50, maxServers: null, quotaDisabled: false,
  usage: { cpuMillicores: 0, memoryMib: 0, storageGi: 0, serverCount: 0, ...usage }
});
const fabric = { cpu: 4000, mem: 6144, disk: 20 };

test('a game that wants more gets what is there', () => {
  const room = roomOf(quota());
  assert.deepEqual(fit(fabric, room), { cpu: 2000, mem: 4096, disk: 20 });
  assert.deepEqual(tooBig(fit(fabric, room), room, true), {});
  assert.deepEqual(Object.keys(tooBig(fabric, room, true)), ['cpu', 'mem']);
  assert.equal(tooBig(fabric, room, true).mem, 'Only 4 GiB free.');
  assert.deepEqual(fit(fabric, null), fabric);
});

test('while another server uses everything, the next one is made for later', () => {
  const room = roomOf(quota({ cpuMillicores: 2000, memoryMib: 4096, storageGi: 40, serverCount: 1 }));
  assert.equal(canRunNow(room), false);
  const size = fit(fabric, room);
  assert.deepEqual(size, { cpu: 2000, mem: 4096, disk: 10 });
  assert.deepEqual(tooBig(size, room, false), {});
  assert.equal(tooBig(size, room, true).cpu, 'Only 0 free.');
});

test('a server that is resized does not compete with itself', () => {
  const own = { status: 'running', storageSizeGi: 20, resourceLimits: { cpuLimit: '2000m', memoryLimit: '4096Mi' } } as Server;
  const used = quota({ cpuMillicores: 2000, memoryMib: 4096, storageGi: 20, serverCount: 1 });
  assert.deepEqual(roomOf(used, own).free, { cpu: 2000, mem: 4096, disk: 50 });
  assert.equal(roomOf(used, { ...own, status: 'stopped' } as Server).free.cpu, 0);
});

test('only real limits of the right owner count', () => {
  const mine = { isAdmin: false, user: quota(), groups: [{ ...quota(), principalType: 'group' as const, principalId: 'g', cpuMillicores: null, memoryMib: null, storageGi: null }] };
  assert.equal(quotaOf(mine, 'user', 'me')?.principalId, 'me');
  assert.equal(quotaOf(mine, 'user', 'someone'), null);
  assert.equal(quotaOf(mine, 'group', 'g'), null);
  assert.equal(quotaOf({ ...mine, isAdmin: true }, 'user', 'me'), null);
  assert.equal(isLimited({ ...quota(), quotaDisabled: true }), false);
});
