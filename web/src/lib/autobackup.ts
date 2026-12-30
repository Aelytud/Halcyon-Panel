/** The simple shape of a backup schedule: some weekdays, one time of day. */
export interface BackupPlan {
  /** 0 is Sunday, as in cron. */
  days: number[];
  /** "HH:MM" */
  time: string;
}

export const EVERY_DAY = [0, 1, 2, 3, 4, 5, 6];
export const DEFAULT_KEEP = 14;
/** What the server keeps when a schedule does not say. */
export const SERVER_KEEP = 30;

/** Null when the expression says more than weekdays and one time, those are edited under Schedules. */
export function planOf(cron: string): BackupPlan | null {
  const m = /^(\d{1,2}) (\d{1,2}) \* \* (\*|[0-7](?:-[0-7])?(?:,[0-7](?:-[0-7])?)*)$/.exec(cron.trim().replace(/\s+/g, ' '));
  if (!m || Number(m[1]) > 59 || Number(m[2]) > 23) return null;
  const days = new Set<number>();
  for (const part of m[3] === '*' ? ['0-6'] : m[3]!.split(',')) {
    const [a, b = a] = part.split('-').map(Number) as [number, number?];
    if (a > b!) return null;
    for (let d = a; d <= b!; d++) days.add(d % 7);
  }
  return { days: [...days].sort(), time: `${m[2]!.padStart(2, '0')}:${m[1]!.padStart(2, '0')}` };
}

export function cronOf({ days, time }: BackupPlan): string {
  const [h, m] = time.split(':').map(Number);
  return `${m} ${h} * * ${days.length === 7 ? '*' : [...days].sort().join(',')}`;
}

export function keepOf(payload: Record<string, unknown> | null | undefined): number {
  return typeof payload?.keep === 'number' ? payload.keep : SERVER_KEEP;
}

export function keepOptions(current: number): { value: string; label: string }[] {
  return [...new Set([7, 14, 30, 60, current])].sort((a, b) => a - b).map((n) => ({ value: String(n), label: `The newest ${n}` }));
}
