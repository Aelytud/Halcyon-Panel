/**
 * Turns the Kubernetes scheduler's message ("0/1 nodes are available: 1 Insufficient cpu. ...")
 * into something a person can act on.
 */

export type Blocker = 'cpu' | 'memory' | 'gpu' | 'affinity' | 'taint' | 'volume' | 'ports' | 'notready';

export interface SchedulingProblem {
  /** Nodes the scheduler looked at, when it said so. */
  total: number | null;
  /** What stopped the server, most important first. */
  blockers: Blocker[];
  /** The scheduler's own words, for the details line. */
  raw: string;
}

const PATTERNS: [RegExp, Blocker][] = [
  [/Insufficient cpu/i, 'cpu'],
  [/Insufficient memory/i, 'memory'],
  [/Insufficient [\w./-]*gpu/i, 'gpu'],
  [/didn't match Pod's node affinity|node\(s\) didn't match node selector/i, 'affinity'],
  [/untolerated taint|had taint/i, 'taint'],
  [/unbound immediate PersistentVolumeClaims|volume node affinity conflict|pod has unbound/i, 'volume'],
  [/didn't have free ports/i, 'ports'],
  [/node\(s\) were unschedulable|not-ready|node\.kubernetes\.io\/unreachable/i, 'notready']
];

/** Null when the text is not a scheduling failure. */
export function parseScheduling(message: string | null | undefined): SchedulingProblem | null {
  if (!message || !/nodes are available|Insufficient|didn't match|untolerated taint|unbound/i.test(message)) return null;
  const m = message.match(/(\d+)\/(\d+) nodes are available/);
  let blockers = PATTERNS.filter(([re]) => re.test(message)).map(([, b]) => b);
  // A node that is down carries an "unreachable" / "not-ready" taint: that is one problem, not two.
  if (blockers.includes('notready') && !/taint \{(?!node\.kubernetes\.io\/(unreachable|not-ready))/.test(message)) {
    blockers = blockers.filter((b) => b !== 'taint');
  }
  if (!blockers.length) return null;
  // The scheduler appends the preemption verdict to the same text; it is noise here.
  const raw = message.replace(/\s*preemption:.*$/i, '').replace(/^.*?workload not ready:\s*/i, '').trim();
  return { total: m ? Number(m[2]) : null, blockers, raw };
}

export const BLOCKER_TEXT: Record<Blocker, string> = {
  cpu: 'Not enough free CPU on any node.',
  memory: 'Not enough free memory on any node.',
  gpu: 'No node has a free GPU.',
  affinity: 'The node this server is pinned to is not available.',
  taint: 'The remaining nodes do not accept game servers (taints).',
  volume: 'The server\'s storage is bound to a node that is not available.',
  ports: 'The server\'s host ports are already taken on every node.',
  notready: 'Nodes are down or cordoned.'
};

/** One short line for the console divider. */
export function schedulingShort(p: SchedulingProblem): string {
  const first = p.blockers[0] ?? 'cpu';
  if (first === 'cpu' && p.blockers.includes('memory')) return 'waiting for a node with enough CPU and memory';
  if (first === 'cpu') return 'waiting for a node with enough free CPU';
  if (first === 'memory') return 'waiting for a node with enough free memory';
  return 'waiting for a node: ' + BLOCKER_TEXT[first].replace(/\.$/, '').toLowerCase();
}
