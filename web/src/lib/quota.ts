import { parseCpuMillicores, parseMemoryBytes, type MyQuotasResponse, type PrincipalQuotaRecord, type Server } from './types/halcyon.ts';

/** Millicores, MiB and GiB, as contingents are counted. */
export interface Size {
  cpu: number;
  mem: number;
  disk: number;
}
export interface Room {
  /** What is not taken by other servers; Infinity without a limit. */
  free: Size;
  total: Size;
  servers: number;
}

/** Below this no game starts, so a smaller rest counts as nothing left. */
const LEAST = { cpu: 500, mem: 512 };

export function isLimited(q: PrincipalQuotaRecord | null | undefined): q is PrincipalQuotaRecord {
  return !!q && !q.quotaDisabled && [q.cpuMillicores, q.memoryMib, q.storageGi, q.maxServers].some((v) => v != null);
}

const runs = (s: Server): boolean => ['running', 'starting', 'degraded'].includes(s.status);

/** The contingent that counts for servers of this owner, if the person may know it. */
export function quotaOf(mine: MyQuotasResponse | null, ownerType: 'user' | 'group', ownerId: string | null | undefined): PrincipalQuotaRecord | null {
  if (!mine || mine.isAdmin) return null;
  const q = [mine.user, ...mine.groups].find((x) => x.principalType === ownerType && x.principalId === ownerId);
  return isLimited(q) ? q : null;
}

/** `own`: a server whose size is being changed; what it uses now is free for itself. */
export function roomOf(q: PrincipalQuotaRecord, own?: Server): Room {
  const counted = own && !own.quotaExempt;
  const running = counted && runs(own);
  const left = (limit: number | null | undefined, used: number, mine: number): number => (limit == null ? Infinity : Math.max(0, limit - used + mine));
  return {
    free: {
      cpu: left(q.cpuMillicores, q.usage.cpuMillicores, running ? parseCpuMillicores(own.resourceLimits.cpuLimit) : 0),
      mem: left(q.memoryMib, q.usage.memoryMib, running ? parseMemoryBytes(own.resourceLimits.memoryLimit) / 1024 ** 2 : 0),
      disk: left(q.storageGi, q.usage.storageGi, counted ? own.storageSizeGi : 0)
    },
    total: { cpu: q.cpuMillicores ?? Infinity, mem: q.memoryMib ?? Infinity, disk: q.storageGi ?? Infinity },
    servers: left(q.maxServers, q.usage.serverCount, counted ? 1 : 0)
  };
}

/** Enough is free for a server that starts right away; otherwise it has to wait for another one. */
export function canRunNow(room: Room): boolean {
  return room.free.cpu >= Math.min(LEAST.cpu, room.total.cpu) && room.free.cpu > 0 && room.free.mem >= Math.min(LEAST.mem, room.total.mem) && room.free.mem > 0;
}

/** As much of the wanted size as there is room for. */
export function fit(wanted: Size, room: Room | null): Size {
  if (!room) return wanted;
  const from = canRunNow(room) ? room.free : room.total;
  const floor = (n: number, step: number): number => Math.floor(n / step) * step;
  return {
    cpu: Math.min(wanted.cpu, floor(from.cpu, 100)),
    mem: Math.min(wanted.mem, floor(from.mem, 256)),
    disk: Math.min(wanted.disk, Math.floor(room.free.disk))
  };
}

/** One sentence per number that is too big. Whoever does not start now only has to stay below the whole. */
export function tooBig(size: Size, room: Room | null, starts: boolean): Partial<Record<keyof Size, string>> {
  if (!room) return {};
  const limit = starts ? room.free : room.total;
  const word = starts ? 'free' : 'in your contingent';
  const round = (n: number): number => Math.floor(n * 100) / 100;
  const out: Partial<Record<keyof Size, string>> = {};
  if (size.cpu > limit.cpu) out.cpu = `Only ${round(limit.cpu / 1000)} ${word}.`;
  if (size.mem > limit.mem) out.mem = `Only ${round(limit.mem / 1024)} GiB ${word}.`;
  if (size.disk > room.free.disk) out.disk = `Only ${room.free.disk} GiB free.`;
  return out;
}
