/*
 * Fake Halcyon API for UI work without Postgres or a cluster: `npm run dev:mock`.
 * Templates come from examples/templates (the same files the image ships); servers, logs and
 * stats are simulated. Power actions change state after a few seconds, the console streams
 * like the real one (including the "[halcyon] log stream ended." marker after a stop).
 */
import { readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { IncomingMessage } from 'node:http';
import type { Duplex } from 'node:stream';
import { DAY, HOUR, MIN, MockError, MockRouter, acceptWebSocket, authRoutes, iso, mockPlugin, type MockSocket } from './mock-kit';

// ---------------------------------------------------------------------------------------------
// A small YAML subset reader (maps, lists, `|` blocks, quoted scalars): enough for templates.
// ---------------------------------------------------------------------------------------------
function parseYaml(src: string): any {
  const lines = src.replace(/\r/g, '').split('\n');
  let i = 0;
  const indentOf = (l: string) => l.length - l.trimStart().length;
  const skip = () => {
    while (i < lines.length && (/^\s*(#.*)?$/.test(lines[i]!))) i++;
  };
  const scalar = (raw: string): any => {
    const v = raw.trim();
    if (v === '{}') return {};
    if (v === '[]') return [];
    if (/^".*"$/.test(v)) return v.slice(1, -1).replace(/\\"/g, '"');
    if (/^'.*'$/.test(v)) return v.slice(1, -1);
    if (v === 'true') return true;
    if (v === 'false') return false;
    if (v === 'null' || v === '~') return null;
    if (/^-?\d+(\.\d+)?$/.test(v)) return Number(v);
    return v;
  };
  const block = (indent: number): string => {
    const out: string[] = [];
    while (i < lines.length && (lines[i]!.trim() === '' || indentOf(lines[i]!) > indent)) {
      out.push(lines[i]!);
      i++;
    }
    const pad = Math.min(...out.filter((l) => l.trim()).map(indentOf));
    return out.map((l) => l.slice(pad)).join('\n').replace(/\n+$/, '') + '\n';
  };
  const value = (rest: string, indent: number): any => {
    const r = rest.replace(/\s+#.*$/, '');
    if (r.trim() === '|' || r.trim() === '|-') return block(indent);
    if (r.trim() !== '') return scalar(r);
    skip();
    if (i >= lines.length || indentOf(lines[i]!) <= indent) return null;
    return node(indentOf(lines[i]!));
  };
  const node = (indent: number): any => {
    skip();
    if (lines[i]!.trimStart().startsWith('- ')) {
      const arr: any[] = [];
      while (i < lines.length) {
        skip();
        if (i >= lines.length) break;
        const l = lines[i]!;
        if (indentOf(l) !== indent || !l.trimStart().startsWith('- ')) break;
        const item = l.trimStart().slice(2);
        if (/^[\w.-]+:( |$)/.test(item)) {
          // A map inside the list: rewrite "- key: v" as "  key: v" and parse as a map.
          lines[i] = ' '.repeat(indent + 2) + item;
          arr.push(node(indent + 2));
        } else {
          i++;
          arr.push(scalar(item));
        }
      }
      return arr;
    }
    const obj: Record<string, any> = {};
    while (i < lines.length) {
      skip();
      if (i >= lines.length) break;
      const l = lines[i]!;
      if (indentOf(l) !== indent) break;
      const m = l.trim().match(/^("?[^":]+"?):(.*)$/);
      if (!m) break;
      i++;
      obj[m[1]!.replace(/"/g, '')] = value(m[2]!, indent);
    }
    return obj;
  };
  return node(0);
}

// ---------------------------------------------------------------------------------------------
// Templates
// ---------------------------------------------------------------------------------------------
const TEMPLATE_DIR = resolve(process.cwd(), '../examples/templates');
function loadTemplates() {
  return readdirSync(TEMPLATE_DIR)
    .filter((f) => f.endsWith('.yaml'))
    .sort()
    .map((f, n) => {
      const yamlSpec = readFileSync(resolve(TEMPLATE_DIR, f), 'utf8');
      const spec = parseYaml(yamlSpec);
      return {
        id: `00000000-0000-4000-8000-${String(n + 1).padStart(12, '0')}`,
        slug: spec.metadata.id,
        name: spec.metadata.name,
        category: spec.metadata.category ?? 'game',
        source: spec.metadata.source ?? 'native',
        yamlSpec,
        spec,
        createdAt: iso(30 * DAY),
        updatedAt: iso(2 * DAY)
      };
    });
}
let templates = loadTemplates();
const tpl = (slug: string) => templates.find((t) => t.slug === slug) ?? templates[0]!;

// ---------------------------------------------------------------------------------------------
// Servers
// ---------------------------------------------------------------------------------------------
type Status = 'stopped' | 'starting' | 'stopping' | 'running' | 'degraded' | 'failed' | 'unknown';
interface MockServer {
  id: string;
  name: string;
  slug: string;
  templateSlug: string;
  status: Status;
  statusMessage?: string | null;
  startedAt: number | null;
  cpu: string;
  mem: string;
  storageGi: number;
  ip: string;
  nodePort: number;
  log: string[];
  sockets: Set<MockSocket>;
  dnsName?: string | null;
  node?: string;
  owner?: string;
  clusterWarning?: string;
  dnsProblem?: string;
  quotaExempt?: boolean;
}

const PAPER_BOOT = [
  'Starting org.bukkit.craftbukkit.Main',
  '[{t}] INFO]: [bootstrap] Running Java 21 (OpenJDK 64-Bit Server VM 21.0.13.1+2-LTS) on Linux 6.18.65-talos (amd64)',
  '[{t}] INFO]: [bootstrap] Loading Paper 1.21.11-133 for Minecraft 1.21.11',
  '[{t}] INFO]: [PluginInitializerManager] Initializing plugins...',
  '[{t}] INFO]: Loaded 1470 recipes',
  '[{t}] INFO]: Starting minecraft server version 1.21.11',
  '[{t}] INFO]: Default game type: SURVIVAL',
  '[{t}] INFO]: Starting Minecraft server on *:25565',
  '[{t}] INFO]: Preparing level "world"',
  '[{t}] INFO]: Preparing spawn area: 100%',
  '[{t}] INFO]: Done preparing level "world" (1.108s)',
  '[{t}] INFO]: Done (18.910s)! For help, type "help"',
  '[{t}] WARN]: You are running the latest build for your Minecraft version (1.21.11)'
];
const PAPER_STOP = [
  '[{t}] INFO]: Stopping the server',
  '[{t}] INFO]: Saving players',
  '[{t}] INFO]: Saving worlds',
  "[{t}] INFO]: Saving chunks for level 'ServerLevel[world]'/minecraft:overworld",
  '[{t}] INFO]: ThreadedAnvilChunkStorage: All dimensions are saved',
  '[{t}] INFO]: All RegionFile I/O tasks to complete'
];
const SDTD_BOOT = [
  '[sdtdserver] Checking for updates (branch: stable)...',
  '[sdtdserver] Server is up to date.',
  '2026-12-14T10:00:41 0.512 INF Command line arguments: 7DaysToDieServer.x86_64 -configfile=serverconfig.xml',
  '2026-12-14T10:00:44 3.112 INF [EOS] Initializing',
  '2026-12-14T10:01:02 21.004 INF Loaded (local): worldglobal',
  '2026-12-14T10:01:20 39.870 INF GameServer.Init successful',
  '2026-12-14T10:01:21 40.002 INF [Web] Started Webserver on port 8080'
];
const now = () => new Date().toTimeString().slice(0, 8);
const lines = (tplLines: string[]) => tplLines.map((l) => l.replace('{t}', now()));

function mk(id: string, name: string, templateSlug: string, status: Status, opts: Partial<MockServer> = {}): MockServer {
  const boot = templateSlug.includes('7dtd') ? SDTD_BOOT : PAPER_BOOT;
  return {
    id,
    name,
    slug: name.toLowerCase().replace(/[^a-z0-9]+/g, '-'),
    templateSlug,
    status,
    startedAt: status === 'running' ? Date.now() - 25 * MIN : null,
    cpu: '4000m',
    mem: '6Gi',
    storageGi: 20,
    ip: '10.10.20.201',
    nodePort: 32495,
    log: status === 'stopped' ? [...lines(boot), 'stop', ...lines(PAPER_STOP)] : lines(boot),
    sockets: new Set(),
    ...opts
  };
}

const servers: MockServer[] = [
  mk('7a1f0c55-1111-4c3a-9e01-000000000001', 'Survival', 'minecraft-paper', 'running', { dnsName: 'survival', node: 'k8s-main-01' }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000002', 'Horde Night', '7dtd', 'running', { cpu: '4000m', mem: '10Gi', storageGi: 25, nodePort: 32611 }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000003', 'Creative', 'minecraft-paper', 'stopped', { nodePort: 32496 }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000004', 'Factory', 'satisfactory', 'degraded', { cpu: '6000m', mem: '12Gi', storageGi: 30, nodePort: 32701, statusMessage: '0/3 nodes are available: 1 node(s) had untolerated taint {node.kubernetes.io/unreachable: }, 2 Insufficient cpu. no new claims to deallocate, preemption: 0/3 nodes are available: 3 No preemption victims found for incoming pod.' }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000005', 'Modpack test', 'minecraft-paper', 'failed', { statusMessage: 'Back-off restarting failed container game (exit code 1: java.lang.OutOfMemoryError)', nodePort: 32497 }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000006', 'Night Shift', 'egg-abiotic-factor', 'running', { nodePort: 32720, node: 'k8s-game-01' }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000007', 'Lab Rats', 'egg-hollow-station', 'stopped', { nodePort: 32722 }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000008', 'Weekend world', 'valheim', 'starting', { nodePort: 32723, statusMessage: 'Installing game files (init container install)' }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000009', 'Old test', 'terraria', 'stopping', { nodePort: 32724, node: 'k8s-game-03' }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000010', 'The very long name of a server somebody made in a hurry', 'factorio', 'running', { nodePort: 32725, dnsName: 'the-very-long-name-of-a-server-somebody-made', node: 'k8s-game-03', owner: 'maximilian.mustermann', dnsProblem: 'Cloudflare refused the record: the zone is not part of this account.' }),
  mk('7a1f0c55-1111-4c3a-9e01-000000000011', 'Event', 'palworld', 'unknown', { nodePort: 32726, node: 'k8s-game-02', quotaExempt: true, clusterWarning: 'Node k8s-game-02 does not answer. The state of this server is not known.' })
];
/** `many`: a long list, to see how it scrolls, wraps and filters. */
const crowd = Array.from({ length: 28 }, (_, i) =>
  mk(`7a1f0c55-2222-4c3a-9e01-${String(i).padStart(12, '0')}`, `World ${i + 1}`, ['minecraft-paper', 'valheim', 'terraria', 'factorio'][i % 4]!, i % 3 ? 'stopped' : 'running', { nodePort: 33000 + i, dnsName: `world-${i + 1}` })
);
const listFor = (modes: Set<string>) => (modes.has('empty') ? [] : modes.has('many') ? [...servers, ...crowd] : modes.has('member') ? servers.slice(0, 3) : servers);
const find = (id: string) => {
  const s = servers.find((x) => x.id === id) ?? crowd.find((x) => x.id === id);
  if (!s) throw new MockError(404, 'not_found', 'server not found');
  return s;
};

function emit(s: MockServer, text: string[]): void {
  s.log.push(...text);
  s.log = s.log.slice(-2000);
  for (const ws of s.sockets) ws.send(text.join('\n') + '\n');
}

const SERVER_PERMS = ['server.view', 'server.create', 'server.delete', 'server.power', 'server.console.read', 'server.console.write', 'server.files.read', 'server.files.write', 'server.backups.manage', 'server.schedules.manage', 'server.config.edit', 'server.mods.manage'];

/** What a friend with read access sees (`member`). */
const MEMBER_PERMS = ['server.view', 'server.console.read', 'server.files.read'];

const banners = new Map<string, { image: string; revision: string }>();
const icons = new Map<string, { image: string; revision: string }>();
const isSrv = (s: MockServer) => s.templateSlug.includes('minecraft');
const ZONE = 'play.andefy.test';
function toDto(s: MockServer, member = false) {
  const t = tpl(s.templateSlug);
  const ports = (t.spec.spec.ports ?? []).map((p: any, n: number) => ({
    id: `${s.id}-p${n}`,
    serverId: s.id,
    name: p.name,
    port: p.port,
    protocol: p.protocol,
    exposure: p.exposure ?? 'loadbalancer',
    externalIp: p.exposure === 'internal' ? null : s.ip,
    externalPort: p.exposure === 'internal' ? null : s.nodePort + n,
    allocatedPort: p.exposure === 'internal' ? null : s.nodePort + n
  }));
  return {
    id: s.id,
    name: s.name,
    slug: s.slug,
    templateId: t.id,
    templateSlug: s.templateSlug,
    runtime: 'k8s-pod',
    ownerType: 'user',
    ownerUserId: 'dev-alex',
    ownerName: s.owner ?? 'alex',
    preferredNode: null,
    schedulingMode: 'preferred',
    k8sNamespace: 'halcyon-games',
    storageClass: 'game',
    storageSizeGi: s.storageGi,
    envVars: Object.fromEntries((t.spec.spec.variables ?? []).map((v: any) => [v.key, String(v.default ?? '')])),
    resourceLimits: { cpuRequest: s.templateSlug === 'satisfactory' ? s.cpu : '1000m', memoryRequest: s.templateSlug === 'satisfactory' ? '8Gi' : '2Gi', cpuLimit: s.cpu, memoryLimit: s.mem },
    status: s.status,
    statusMessage: s.statusMessage ?? null,
    image: t.spec.spec.image?.default ?? null,
    activeNode: s.status === 'stopped' || s.status === 'degraded' ? null : (s.node ?? 'k8s-game-01'),
    ports,
    dnsName: s.dnsName ?? null,
    dnsFqdn: s.dnsName ? `${s.dnsName}.${ZONE}` : null,
    dnsDomainId: s.dnsName ? 'dom1' : null,
    dnsPublic: Boolean(s.dnsName),
    dnsSrvService: isSrv(s) ? '_minecraft._tcp' : null,
    dnsSrvPort: isSrv(s) ? 'game' : null,
    loadBalancerId: 'lb1',
    loadBalancerName: 'Home router',
    quotaExempt: Boolean(s.quotaExempt),
    clusterWarning: s.clusterWarning ?? null,
    dns: s.dnsName
      ? {
          hostname: `${s.dnsName}.${ZONE}`,
          address: isSrv(s) ? `${s.dnsName}.${ZONE}` : `${s.dnsName}.${ZONE}:${s.nodePort}`,
          ...(s.dnsProblem ? { problem: s.dnsProblem } : {}),
          records: [
            { scope: 'internal', kind: 'A', name: `${s.dnsName}.${ZONE}`, value: s.ip, ttl: 60 },
            { scope: 'public', kind: 'CNAME', name: `${s.dnsName}.${ZONE}`, value: s.dnsProblem ? null : 'home.example.test', ttl: 300 },
            ...(isSrv(s) ? [{ scope: 'public', kind: 'SRV', name: `_minecraft._tcp.${s.dnsName}.${ZONE}`, value: `0 0 ${s.nodePort} ${s.dnsName}.${ZONE}`, ttl: 300 }] : [])
          ]
        }
      : null,
    createdAt: iso(12 * DAY),
    updatedAt: iso(HOUR),
    bannerRevision: banners.get(s.id)?.revision ?? null,
    iconRevision: icons.get(s.id)?.revision ?? null,
    myPermissions: member ? MEMBER_PERMS : SERVER_PERMS,
    canManageAccess: !member
  };
}

function power(s: MockServer, action: string): void {
  const isMc = s.templateSlug.includes('minecraft');
  if (action === 'start' || action === 'restart') {
    if (action === 'restart') emit(s, lines(PAPER_STOP));
    s.status = 'starting';
    s.statusMessage = 'Pulling image and starting the container';
    setTimeout(() => {
      s.status = 'running';
      s.statusMessage = null;
      s.startedAt = Date.now();
      emit(s, lines(isMc ? PAPER_BOOT : SDTD_BOOT));
    }, 4000);
  } else if (action === 'stop' || action === 'kill') {
    s.status = 'stopping';
    if (isMc && action === 'stop') emit(s, ['stop', ...lines(PAPER_STOP)]);
    setTimeout(() => {
      s.status = 'stopped';
      s.startedAt = null;
      for (const ws of s.sockets) ws.send('[halcyon] log stream ended.\n');
    }, action === 'kill' ? 500 : 2500);
  }
}

// Running servers chatter a little.
setInterval(() => {
  for (const s of servers) {
    if (s.status !== 'running' || Math.random() < 0.6) continue;
    const msg = s.templateSlug.includes('7dtd')
      ? `${new Date().toISOString().slice(0, 19)} ${(Math.random() * 9000).toFixed(3)} INF Time: ${Math.floor(Math.random() * 90)}m FPS: ${(28 + Math.random() * 4).toFixed(2)} Heap: ${(2100 + Math.random() * 300).toFixed(1)}MB Ply: 2 Zom: ${Math.floor(Math.random() * 40)}`
      : `[${now()} INFO]: ${['Steve joined the game', 'Steve has made the advancement [Stone Age]', 'Alex left the game', 'Can\'t keep up! Is the server overloaded? Running 2154ms or 43 ticks behind'][Math.floor(Math.random() * 4)]}`;
    emit(s, [msg]);
  }
}, 5000);

// ---------------------------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------------------------
const r = new MockRouter();
// Before authRoutes: its empty group list is only a fallback (the first matching route wins).
const groups = [
  { name: 'grp-halcyon-admins', description: 'Runs the cluster.', permissions: [...SERVER_PERMS, 'node.select', 'templates.manage', 'tokens.manage'], builtin: true, autoDiscovered: false, updatedAt: iso(40 * DAY) },
  { name: 'grp-halcyon-friends', description: 'Can start and join the shared servers.', permissions: SERVER_PERMS.filter((p) => /view|start|stop|restart|console\.read/.test(p)), builtin: false, autoDiscovered: false, updatedAt: iso(3 * DAY) },
  { name: 'grp-halcyon-modders', description: null, permissions: [], builtin: false, autoDiscovered: true, updatedAt: iso(2 * HOUR) }
];
r.get('/api/v1/rbac/groups', () => ({ groups, groupPrefix: 'grp-halcyon-', adminGroups: ['grp-halcyon-admins'] }));
r.put('/api/v1/rbac/groups/:name', ({ params, body }) => {
  const g = groups.find((x) => x.name === params.name);
  const next = { name: String(params.name), description: body?.description ?? null, permissions: body?.permissions ?? [], builtin: g?.builtin ?? false, autoDiscovered: false, updatedAt: iso() };
  if (g) Object.assign(g, next);
  else groups.push(next);
  return next;
});
r.delete('/api/v1/rbac/groups/:name', ({ params }) => {
  const i = groups.findIndex((x) => x.name === params.name);
  if (i >= 0) groups.splice(i, 1);
  return { deleted: i >= 0 };
});
authRoutes(r);

const CREATOR = { userId: 'u2', groupIds: ['g1', 'g2'], groupNames: ['friends', 'family'], roleNames: [], permissions: ['server.view', 'server.create', 'server.power', 'server.config.edit', 'server.console.read'], isAdmin: false };
r.get('/api/v1/access', ({ modes }) => modes.has('limited') ? CREATOR : modes.has('nobody') ? { userId: 'u9', groupIds: [], groupNames: [], roleNames: [], permissions: [], isAdmin: false } : modes.has('member') ? { userId: 'u2', groupIds: ['g1'], groupNames: ['friends'], roleNames: [], permissions: ['server.view'], isAdmin: false, hasServerGrants: true } : ({ userId: 'dev-alex', groupIds: [], groupNames: ['halcyon-admins'], roleNames: ['admin'], permissions: ['*'], isAdmin: true }));
// Domains, load balancers and contingents.
const users = [
  { id: 'dev-alex', username: 'alex', displayName: 'Alex', email: 'alex@example.test', access: true },
  { id: 'u2', username: 'sam', displayName: 'Sam', email: 'sam@example.test', access: true },
  { id: 'u3', username: 'maximilian.mustermann', displayName: 'Maximilian Mustermann', email: 'maximilian@example.test', access: false }
];
const peopleGroups = [
  { id: 'g1', authentikGroupName: 'friends', displayName: 'Friends', syncedAt: iso(HOUR), members: 7 },
  { id: 'g2', authentikGroupName: 'family', displayName: 'Family', syncedAt: iso(HOUR), members: 1 }
];
let domains: any[] = [
  { id: 'dom1', zone: ZONE, cloudflareZoneId: 'cf1', isDefault: true, allowApex: false, allowAllUsers: true, publicEnabled: true, canUseApex: false, reservedNames: [], permissions: [], createdAt: iso(40 * DAY), updatedAt: iso(DAY) },
  { id: 'dom2', zone: 'example.test', cloudflareZoneId: null, isDefault: false, allowApex: true, allowAllUsers: false, publicEnabled: false, canUseApex: true, reservedNames: ['admin', 'www'], permissions: [{ id: 'dp1', domainId: 'dom2', principalType: 'group', principalId: 'g1', principalName: 'friends', allowApex: false }], createdAt: iso(20 * DAY), updatedAt: iso(DAY) }
];
let balancers: any[] = [
  { id: 'lb1', name: 'Home router', slug: 'primary', internalIp: '10.0.0.201', publicTarget: '203.0.113.10', portRangeStart: 25500, portRangeEnd: 25999, isDefault: true, allowAllUsers: true, enabled: true, notes: '', allocatedPorts: 14, permissions: [], createdAt: iso(40 * DAY), updatedAt: iso(DAY) },
  { id: 'lb2', name: 'Rented proxy', slug: 'proxy', internalIp: '10.0.0.202', publicTarget: 'proxy.example.test', portRangeStart: 30000, portRangeEnd: 30100, isDefault: false, allowAllUsers: false, enabled: false, notes: '', allocatedPorts: 0, permissions: [], createdAt: iso(4 * DAY), updatedAt: iso(DAY) }
];
let networking = { portRangeStart: 25500, portRangeEnd: 25999, hideInternalIps: true, cloudflareEnabled: true, unifiEnabled: true };
const usage = (cpu: number, mem: number, disk: number, n: number) => ({ cpuMillicores: cpu, memoryMib: mem, storageGi: disk, serverCount: n });
const quotas: any[] = [
  { id: 'q1', principalType: 'group', principalId: 'g1', principalName: 'friends', cpuMillicores: 8000, memoryMib: 16384, storageGi: 100, maxServers: 4, quotaDisabled: false, usage: usage(5200, 9216, 60, 3), updatedAt: iso(DAY) },
  { id: null, principalType: 'group', principalId: 'g2', principalName: 'family', quotaDisabled: false, usage: usage(0, 0, 0, 0) },
  { id: 'q2', principalType: 'user', principalId: 'dev-alex', principalName: 'alex', quotaDisabled: true, usage: usage(21000, 40960, 210, 9), updatedAt: iso(DAY) },
  { id: 'q3', principalType: 'user', principalId: 'u2', principalName: 'sam', cpuMillicores: 4000, memoryMib: null, storageGi: 20, maxServers: null, quotaDisabled: false, usage: usage(4000, 6144, 20, 1), updatedAt: iso(DAY) },
  { id: null, principalType: 'user', principalId: 'u3', principalName: 'maximilian.mustermann', quotaDisabled: false, usage: usage(1000, 4096, 10, 1) }
];
r.get('/api/v1/dns', () => ({ enabled: domains.length > 0, zone: ZONE, internal: true, public: true, domains, defaultDomainId: domains.find((d) => d.isDefault)?.id ?? null, ...networking }));
r.get('/api/v1/dns/check', ({ query }) => query.get('subdomain') === 'taken' ? { available: false, reason: 'Another server already uses this name.' } : { available: true });
r.get('/api/v1/rbac/synced-groups', () => peopleGroups);
r.get('/api/v1/rbac/users', () => users);
r.get('/api/v1/load-balancers', () => balancers.filter((b) => b.enabled));
/** A person with little room: nothing used, all CPU used (busy) or no disk left (full). */
const small = (modes: Set<string>) => ({ id: null, principalType: 'user', principalId: 'u2', principalName: 'sam', cpuMillicores: 2000, memoryMib: 4096, storageGi: 50, maxServers: null, quotaDisabled: false, usage: modes.has('full') ? usage(0, 0, 50, 2) : modes.has('busy') ? usage(2000, 4096, 20, 1) : usage(0, 0, 0, 0) });
r.get('/api/v1/quotas/me', ({ modes }) => modes.has('limited') ? { isAdmin: false, user: small(modes), groups: [quotas[0], quotas[1]] } : ({ isAdmin: !modes.has('member'), user: quotas.find((q) => q.principalId === (modes.has('member') ? 'u2' : 'dev-alex')), groups: [quotas[0]] }));
r.get('/api/v1/admin/quotas', ({ modes }) => (modes.has('empty') ? quotas.map((q) => ({ ...q, id: null })) : quotas));
r.put('/api/v1/admin/quotas', ({ body }) => Object.assign(quotas.find((q) => q.principalId === body.principalId) ?? {}, body, { id: `q-${body.principalId}`, updatedAt: iso() }));
r.delete('/api/v1/admin/quotas/:id', ({ params }) => { const q = quotas.find((x) => x.id === params.id); if (q) q.id = null; });
r.get('/api/v1/admin/networking', () => networking);
r.put('/api/v1/admin/networking', ({ body }) => (networking = { ...networking, ...body }));
const crud = (path: string, list: () => any[], set: (l: any[]) => void, fresh: () => any) => {
  r.get(`/api/v1/admin/${path}`, ({ modes }) => (modes.has('empty') ? [] : list()));
  r.post(`/api/v1/admin/${path}`, ({ body }) => { const x = { ...fresh(), ...body, id: crypto.randomUUID(), permissions: [], createdAt: iso(), updatedAt: iso() }; set([...list(), x]); return x; });
  r.patch(`/api/v1/admin/${path}/:id`, ({ params, body }) => Object.assign(list().find((x) => x.id === params.id), body));
  r.delete(`/api/v1/admin/${path}/:id`, ({ params }) => { if (list().find((x) => x.id === params.id)?.isDefault) throw new MockError(409, 'conflict', 'This is the default. Choose another default first.'); set(list().filter((x) => x.id !== params.id)); });
  r.put(`/api/v1/admin/${path}/:id/permissions`, ({ params, body }) => { const x = list().find((y) => y.id === params.id); x.permissions = [...x.permissions.filter((p: any) => p.principalId !== body.principalId), { id: crypto.randomUUID(), allowApex: false, ...body, principalName: users.find((u) => u.id === body.principalId)?.username ?? peopleGroups.find((g) => g.id === body.principalId)?.authentikGroupName ?? body.principalId }]; return x; });
  r.delete(`/api/v1/admin/${path}/:id/permissions/:grant`, ({ params }) => { const x = list().find((y) => y.id === params.id); x.permissions = x.permissions.filter((p: any) => p.id !== params.grant); });
};
crud('domains', () => domains, (l) => (domains = l), () => ({ canUseApex: true, reservedNames: [] }));
crud('load-balancers', () => balancers, (l) => (balancers = l), () => ({ allocatedPorts: 0 }));
r.get('/api/v1/admin/cloudflare/zones', () => [{ id: 'z1', name: 'example.com' }, { id: 'z2', name: 'example.org' }, { id: 'z3', name: 'games.example' }, { id: 'z4', name: 'example.test' }, { id: 'z5', name: 'andefy.test' }]);

// Nodes with what runs on them: game servers by their limits, plus some system pods.
const GiB = 1024 ** 3;
const MiB = 1024 ** 2;
function mockWorkloads(node: string) {
  const games = servers
    .filter((s) => s.status !== 'stopped' && s.status !== 'degraded' && (s.node ?? 'k8s-game-01') === node)
    .map((s) => ({
      name: `halcyon-${s.slug}-0`,
      namespace: 'halcyon-games',
      serverId: s.id,
      serverSlug: s.slug,
      phase: s.status === 'running' ? 'Running' : 'Pending',
      cpuRequestMilli: Number.parseInt(s.cpu) || 2000,
      memoryRequestBytes: Number.parseInt(s.mem) * GiB,
      cpuLimitMilli: Number.parseInt(s.cpu) || 2000,
      memoryLimitBytes: Number.parseInt(s.mem) * GiB
    }));
  const sys = (name: string, ns: string, cpu: number, mem: number) => ({ name, namespace: ns, serverId: null, serverSlug: null, phase: 'Running', cpuRequestMilli: cpu, memoryRequestBytes: mem * MiB, cpuLimitMilli: 0, memoryLimitBytes: 0 });
  const system = node === 'k8s-main-01'
    ? [sys('kube-apiserver-k8s-main-01', 'kube-system', 250, 512), sys('etcd-k8s-main-01', 'kube-system', 100, 256), sys('coredns-6f6b679f8f-2xk8d', 'kube-system', 100, 70), sys('authentik-server-7c9d', 'authentik', 500, 1024), sys('postgres-0', 'databases', 1000, 2048), sys('immich-server-5d8f', 'immich', 1500, 4096), sys('halcyon-0', 'halcyon', 100, 128)]
    : [sys('cilium-8kq2m', 'kube-system', 100, 128), sys('longhorn-manager-x7d2', 'longhorn-system', 250, 256), sys('kube-proxy-9fd2l', 'kube-system', 0, 0)];
  return [...games, ...system].sort((a, b) => b.cpuRequestMilli - a.cpuRequestMilli);
}
function mockNode(name: string, ready: boolean, roles: string[], cpu: number, memGi: number, labels: Record<string, string>) {
  const workloads = mockWorkloads(name);
  const cpuReq = workloads.reduce((a, w) => a + w.cpuRequestMilli, 0);
  const memReq = workloads.reduce((a, w) => a + w.memoryRequestBytes, 0);
  return {
    name, ready, roles, labels,
    cpuCapacity: String(cpu), memoryCapacity: `${memGi * 1024 * 1024}Ki`,
    kubeletVersion: 'v1.36.5', osImage: 'Talos (v1.12.0)',
    cpuAllocatableMilli: cpu * 1000 - 200, memoryAllocatableBytes: (memGi - 1) * GiB,
    cpuRequestedMilli: ready ? cpuReq : 0, memoryRequestedBytes: ready ? memReq : 0,
    cpuUsageMilli: ready ? Math.round(cpuReq * 0.45) : null, memoryUsageBytes: ready ? Math.round(memReq * 0.7) : null,
    workloads: ready ? workloads.map((w, i) => ({ ...w, restarts: i % 3 === 1 ? 2 : 0, startedAt: new Date(Date.now() - (i + 1) * 9_300_000).toISOString() })) : [],
    internalIp: `10.10.11.${20 + name.length}`,
    kernelVersion: '6.12.18-talos',
    containerRuntime: 'containerd://2.0.3',
    architecture: 'amd64',
    createdAt: new Date(Date.now() - 41 * 86_400_000).toISOString(),
    readySince: ready ? new Date(Date.now() - 3 * 86_400_000 - 7_200_000).toISOString() : null,
    podsAllocatable: 110,
    ephemeralStorageCapacityBytes: 120 * 1024 ** 3,
    ephemeralStorageAllocatableBytes: 110 * 1024 ** 3,
    conditions: [
      { kind: 'Ready', status: ready ? 'True' : 'Unknown', reason: ready ? 'KubeletReady' : 'NodeStatusUnknown', message: null, since: new Date(Date.now() - 3 * 86_400_000).toISOString() },
      { kind: 'MemoryPressure', status: 'False', reason: null, message: null, since: null },
      { kind: 'DiskPressure', status: 'False', reason: null, message: null, since: null },
      { kind: 'PIDPressure', status: 'False', reason: null, message: null, since: null }
    ],
    taints: roles.includes('control-plane') ? [] : ready ? [] : ['node.kubernetes.io/unreachable:NoSchedule']
  };
}
r.get('/api/v1/nodes', ({ modes }) => modes.has('offline') ? { clusterConnected: false, message: 'Kubernetes API is not reachable: connection refused', nodes: [] } : ({
  clusterConnected: true,
  nodes: [
    mockNode('k8s-main-01', true, ['control-plane'], 8, 32, { 'kubernetes.io/hostname': 'k8s-main-01' }),
    mockNode('k8s-game-01', true, ['worker'], 12, 48, { 'halcyon.io/game': 'true' }),
    mockNode('k8s-game-02', false, [], 12, 48, {}),
    mockNode('k8s-game-03', true, ['worker'], 16, 64, { 'halcyon.io/game': 'true' }),
    { ...mockNode('k8s-game-04', true, ['worker'], 8, 16, { 'halcyon.io/game': 'true' }), conditions: [{ kind: 'Ready', status: 'True' }, { kind: 'MemoryPressure', status: 'True', message: 'kubelet has insufficient memory available' }] },
    mockNode('k8s-edge-01', true, ['worker'], 4, 8, {}),
    mockNode('k8s-gpu-01', true, ['worker'], 24, 96, { 'nvidia.com/gpu.present': 'true' })
  ]
}));

r.get('/api/v1/templates', ({ modes }) => (modes.has('empty') ? [] : (templates = loadTemplates())));
r.post('/api/v1/templates', ({ body }) => {
  if (!/kind:\s*GameTemplate/.test(body?.yaml ?? '')) throw new MockError(422, 'invalid', 'line 1: missing field `apiVersion`');
  return templates[0];
});
r.post('/api/v1/templates/import/pterodactyl', ({ body }) => {
  try { JSON.parse(body?.eggJson ?? ''); } catch { throw new MockError(422, 'invalid', 'This is not an egg: the file is not valid JSON.'); }
  return templates[0];
});
r.delete('/api/v1/templates/:id', ({ params }) => {
  templates = templates.filter((t) => t.id !== params.id);
});

r.get('/api/v1/servers', ({ modes }) => listFor(modes).map((x) => toDto(x, modes.has('member'))));
r.post('/api/v1/servers', ({ body }) => {
  const t = templates.find((x) => x.id === body?.templateId || x.slug === body?.templateSlug) ?? templates[0]!;
  const s = mk(crypto.randomUUID(), String(body?.name ?? 'New server'), t.slug, 'starting', { log: [] });
  servers.push(s);
  power(s, 'start');
  return toDto(s);
});
r.get('/api/v1/servers/:id', ({ params, modes }) => toDto(find(params.id!), modes.has('member')));
r.patch('/api/v1/servers/:id', ({ params, body }) => {
  const s = find(params.id!);
  if (body?.name) s.name = body.name;
  if (body?.resourceLimits) Object.assign(s, { cpu: body.resourceLimits.cpuLimit, mem: body.resourceLimits.memoryLimit });
  if ('quotaExempt' in (body ?? {})) s.quotaExempt = body.quotaExempt;
  if ('dnsName' in (body ?? {})) s.dnsName = body.dnsName;
  return toDto(s);
});
r.delete('/api/v1/servers/:id', ({ params }) => {
  servers.splice(servers.indexOf(find(params.id!)), 1);
});
r.post('/api/v1/servers/:id/power', ({ params, body }) => {
  const s = find(params.id!);
  power(s, String(body?.action ?? 'start'));
  return toDto(s);
});
r.post('/api/v1/servers/:id/reinstall', ({ params }) => toDto(find(params.id!)));
r.put('/api/v1/servers/:id/banner', ({ params, body }) => {
  const id = find(params.id!).id;
  if (!body.image) { banners.delete(id); return null; }
  const revision = String(Date.now());
  banners.set(id, { image: body.image, revision });
  return revision;
});
r.get('/api/v1/servers/:id/banner', ({ params }) => Buffer.from(banners.get(params.id!)?.image ?? '', 'base64'));
r.put('/api/v1/servers/:id/icon', ({ params, body }) => {
  const id = find(params.id!).id;
  if (!body.image) { icons.delete(id); return null; }
  const revision = String(Date.now());
  icons.set(id, { image: body.image, revision });
  return revision;
});
r.get('/api/v1/servers/:id/icon', ({ params }) => Buffer.from(icons.get(params.id!)?.image ?? '', 'base64'));
r.get('/api/v1/servers/:id/stats', ({ params }) => {
  const s = find(params.id!);
  if (s.status !== 'running') return { available: false, message: 'Server is not running', restartCount: 0 };
  return {
    available: true,
    cpuMillicores: Math.round(300 + Math.random() * 900),
    memoryBytes: Math.round((1.05 + Math.random() * 0.2) * 1024 ** 3),
    restartCount: s.id.endsWith('2') ? 1 : 0,
    game: s.templateSlug.includes('minecraft')
      ? { version: 'Paper 1.21.11', players: 3, maxPlayers: 20, map: null, description: 'A quiet world for friends', online: ['Alex', 'Sam', 'maximilian_m'], mods: null }
      : s.templateSlug === 'beammp'
        ? { version: '3.9.3', players: 0, maxPlayers: 8, map: 'gridmap_v2', description: null, online: [], mods: 45 }
        : undefined,
    startedAt: new Date(s.startedAt ?? Date.now()).toISOString()
  };
});
r.get('/api/v1/servers/:id/yaml', ({ params }) => ({
  yaml: `apiVersion: apps/v1\nkind: StatefulSet\nmetadata:\n  name: halcyon-${find(params.id!).slug}\n  namespace: halcyon-games\nspec:\n  replicas: 1\n`
}));
const grants: any[] = [
  { id: 'gr1', principalType: 'user', principalId: 'u2', principalName: 'Sam', role: 'viewer', permissions: ['server.view', 'server.console.read', 'server.files.read'] },
  { id: 'gr2', principalType: 'group', principalId: 'g1', principalName: 'friends', role: 'custom', permissions: ['server.view', 'server.power'] }
];
r.get('/api/v1/servers/:id/permissions', ({ params }) => (params.id!.endsWith('1') ? grants : []));
r.post('/api/v1/servers/:id/permissions', ({ body }) => {
  const g = { id: crypto.randomUUID(), ...body, principalName: users.find((u) => u.id === body.principalId)?.displayName ?? peopleGroups.find((x) => x.id === body.principalId)?.authentikGroupName ?? body.principalId };
  const i = grants.findIndex((x) => x.principalId === body.principalId);
  if (i >= 0) grants[i] = g; else grants.push(g);
  return g;
});
r.delete('/api/v1/servers/:id/permissions/:grant', ({ params }) => { grants.splice(grants.findIndex((g) => g.id === params.grant), 1); });
r.get('/api/v1/servers/:id/share-targets', () => ({ users, groups: peopleGroups }));

let backups: any[] = [
  { id: 'b0', name: 'before-the-big-update-of-the-whole-modpack', snapshotName: 'snap-0', sizeBytes: null, status: 'creating', createdAt: iso(MIN / 3) },
  { id: 'b1', name: 'before-1.21.11', snapshotName: 'snap-1', sizeBytes: 1.8 * 1024 ** 3, status: 'ready', createdAt: iso(3 * DAY) },
  { id: 'b2', name: 'nightly', snapshotName: 'snap-2', sizeBytes: null, status: 'failed', createdAt: iso(4 * DAY) }
];
setTimeout(() => backups.forEach((b) => b.status === 'creating' && ((b.status = 'ready'), (b.sizeBytes = 2.1 * 1024 ** 3))), 90_000);
r.get('/api/v1/servers/:id/backups', ({ params, modes }) => (modes.has('empty') ? [] : backups.map((b) => ({ backend: 'longhorn', ...b, serverId: params.id }))));
r.post('/api/v1/servers/:id/backups', ({ params, body }) => {
  const b = { id: crypto.randomUUID(), serverId: params.id, name: body?.name ?? 'manual', backend: 'longhorn', snapshotName: null, sizeBytes: null as number | null, status: 'creating', createdAt: iso() };
  backups = [b, ...backups];
  setTimeout(() => { b.status = 'ready'; b.sizeBytes = 1.9 * 1024 ** 3; }, 6000);
  return b;
});
r.delete('/api/v1/servers/:id/backups/:b', ({ params }) => { backups = backups.filter((b) => b.id !== params.b); });
let schedules: any[] = [
  { id: 'sc1', name: 'Nightly restart', cronExpr: '0 4 * * *', action: 'restart', payload: {}, enabled: true, lastRunAt: iso(6 * HOUR), createdAt: iso(10 * DAY) },
  { id: 'sc2', name: 'Say good night', cronExpr: '45 23 * * 5,6', action: 'command', payload: { command: 'say The server restarts in 15 minutes, please find a safe place' }, enabled: false, lastRunAt: null, createdAt: iso(2 * DAY) }
];
r.get('/api/v1/servers/:id/schedules', ({ modes }) => (modes.has('empty') ? [] : schedules));
r.post('/api/v1/servers/:id/schedules', ({ body }) => { const x = { ...body, id: crypto.randomUUID(), lastRunAt: null, createdAt: iso() }; schedules = [...schedules, x]; return x; });
r.patch('/api/v1/servers/:id/schedules/:s', ({ params, body }) => { schedules = schedules.map((x) => (x.id === params.s ? { ...x, ...body } : x)); return schedules.find((x) => x.id === params.s); });
r.delete('/api/v1/servers/:id/schedules/:s', ({ params }) => { schedules = schedules.filter((x) => x.id !== params.s); });
r.post('/api/v1/servers/:id/ports', ({ params, body }) => ({ id: crypto.randomUUID(), serverId: params.id, ...body, allocatedPort: body.exposure === 'internal' ? null : (body.externalPort ?? 25533) }));
r.delete('/api/v1/servers/:id/ports/:p', () => undefined);
// Player lists: the game takes changes after two seconds and does not know anybody called "Typo".
let playerGroups: any[] = [
  { id: 'pg1', name: 'Friends', ownerName: 'alex', players: ['Robin_01', 'Notch', 'jeb_'] },
  { id: 'pg2', name: 'Climbing club with a long name', ownerName: 'sam', players: Array.from({ length: 14 }, (_, i) => `Climber_${i + 1}`) }
];
const playerLists = new Map<string, any>();
const listsOf = (id: string) => {
  if (!playerLists.has(id)) playerLists.set(id, { on: true, until: 0, whitelist: { players: ['Alex', 'Steve'], groups: ['pg1'] }, blacklist: { players: ['Griefer99'], groups: [] } });
  return playerLists.get(id);
};
const playersDto = (id: string, modes: Set<string>) => {
  if (modes.has('empty')) return { supported: true, whitelistOn: true, pending: false, whitelist: { players: [], groups: [], notAdded: [], notRemoved: [] }, blacklist: { players: [], groups: [], notAdded: [], notRemoved: [] } };
  const l = listsOf(id);
  const pending = l.until > Date.now() || (l.until > 0 && find(id).status !== 'running');
  const view = (list: 'whitelist' | 'blacklist') => ({ players: [...l[list].players].sort(), groups: playerGroups.filter((g) => l[list].groups.includes(g.id)).map((g) => ({ ...g, canEdit: g.ownerName === 'alex' && !modes.has('member') })), notAdded: pending ? [] : l[list].players.filter((n: string) => n === 'Typo'), notRemoved: [] });
  return { supported: true, whitelistOn: l.on, pending, checkedAt: iso(), whitelist: view('whitelist'), blacklist: view('blacklist') };
};
const changePlayers = (work: (l: any, params: any, body: any) => void) => ({ params, body, modes }: any) => {
  const l = listsOf(params.id);
  work(l, params, body);
  l.until = Date.now() + 2000;
  return playersDto(params.id, modes);
};
const groupDto = (g: any) => ({ ...g, servers: [...playerLists].flatMap(([id, l]) => ['whitelist', 'blacklist'].filter((x) => l[x].groups.includes(g.id)).map((list) => ({ serverId: id, serverName: find(id).name, list }))) });
r.get('/api/v1/player-groups', ({ modes }) => (modes.has('empty') ? [] : (listsOf(servers[0]!.id), playerGroups.map(groupDto))));
r.post('/api/v1/player-groups', ({ body }) => { const g = { id: crypto.randomUUID(), ownerName: 'alex', ...body }; playerGroups = [...playerGroups, g]; return { id: g.id }; });
r.put('/api/v1/player-groups/:id', ({ params, body }) => { playerGroups = playerGroups.map((g) => (g.id === params.id ? { ...g, ...body } : g)); return { id: params.id }; });
r.delete('/api/v1/player-groups/:id', ({ params }) => { playerGroups = playerGroups.filter((g) => g.id !== params.id); });
r.get('/api/v1/servers/:id/players', ({ params, modes }) => playersDto(params.id!, modes));
r.patch('/api/v1/servers/:id/players', changePlayers((l, _, body) => (l.on = body.whitelistOn)));
r.post('/api/v1/servers/:id/players/retry', changePlayers(() => {}));
r.post('/api/v1/servers/:id/players/:list', changePlayers((l, p, body) => (l[p.list].players = [...new Set([...l[p.list].players, ...body.players])])));
r.put('/api/v1/servers/:id/players/:list/groups/:g', changePlayers((l, p) => l[p.list].groups.push(p.g)));
r.delete('/api/v1/servers/:id/players/:list/groups/:g', changePlayers((l, p) => (l[p.list].groups = l[p.list].groups.filter((g: string) => g !== p.g))));
r.delete('/api/v1/servers/:id/players/:list/:name', changePlayers((l, p) => (l[p.list].players = l[p.list].players.filter((n: string) => n !== p.name))));
// Game settings: a change waits until the server is started again.
const gameFields: any[] = [
  ['Server list', 'motd', 'Description', 'The text under the name of the server, up to two lines.', { type: 'text', maxLength: 200, lines: 2 }, 'A quiet world for §6friends§r\n§aNew season since May'],
  ['Server list', 'hide-online-players', 'Hide who is playing', 'The list shows how many play, but no names.', { type: 'switch' }, 'false'],
  ['Players', 'max-players', 'Slots', 'How many can play at the same time.', { type: 'number', min: 0, max: 2147483647, unit: '' }, '20'],
  ['Players', 'player-idle-timeout', 'Kick when idle', 'Minutes without a move until a player is kicked. 0 never kicks.', { type: 'number', min: 0, max: 2147483647, unit: 'min' }, '0'],
  ['Players', 'online-mode', 'Check accounts', 'Only real Minecraft accounts can join. Without it anybody can join under any name.', { type: 'switch' }, 'true'],
  ['Distance and speed', 'view-distance', 'Render distance', 'How far players see. Every step needs clearly more memory and CPU.', { type: 'number', min: 3, max: 32, unit: 'chunks' }, '10'],
  ['Distance and speed', 'simulation-distance', 'Simulation distance', 'How far around players animals, plants and machines keep going.', { type: 'number', min: 3, max: 32, unit: 'chunks' }, '8'],
  ['World and rules', 'difficulty', 'Difficulty', 'How strong monsters are and how much hunger hurts.', { type: 'choice', options: [['peaceful', 'Peaceful'], ['easy', 'Easy'], ['normal', 'Normal'], ['hard', 'Hard']] }, 'normal'],
  ['World and rules', 'pvp', 'Players can hurt each other', '', { type: 'switch' }, 'true'],
  ['World and rules', 'spawn-protection', 'Protected spawn', 'Blocks around the spawn only operators can change. 0 protects nothing.', { type: 'number', min: 0, max: 2147483647, unit: 'blocks' }, '16'],
  ['Resource pack', 'resource-pack', 'Address', 'Link to a resource pack players are offered when they join.', { type: 'text', maxLength: 500, lines: 1 }, '']
].map(([group, key, label, description, kind, value]) => ({ group, key, label, description, kind, default: value, value }));
const gameWanted = new Map<string, Record<string, string>>();
const gameDto = (id: string, modes: Set<string>) => ({ supported: find(id).templateSlug.includes('minecraft'), live: find(id).status === 'running', seenAt: modes.has('empty') ? null : iso(), fields: gameFields.map((f) => { const wanted = gameWanted.get(id)?.[f.key]; return wanted === undefined || wanted === f.value ? f : { ...f, wanted }; }) });
r.get('/api/v1/servers/:id/game-settings', ({ params, modes }) => gameDto(params.id!, modes));
r.patch('/api/v1/servers/:id/game-settings', ({ params, body, modes }) => { gameWanted.set(params.id!, { ...gameWanted.get(params.id!), ...body.values }); return gameDto(params.id!, modes); });
r.get('/api/v1/servers/:id/mods', ({ modes }) => modes.has('empty') ? [] : [
  { name: 'LuckPerms-Bukkit-5.4.150.jar', path: 'plugins/LuckPerms-Bukkit-5.4.150.jar', size: 1_420_331, modified: iso(5 * DAY) },
  { name: 'a-mod-with-a-really-long-file-name-that-somebody-exported-from-a-modpack-1.21.11+build.42-SNAPSHOT.jar', path: 'mods/a-mod.jar', size: 88_420_331, modified: iso(50 * DAY) }
]);
r.delete('/api/v1/servers/:id/mods/:m', () => undefined);
r.get('/api/v1/servers/:id/audit-logs', ({ params, modes }) => modes.has('empty') ? [] : [
  ['server.power.start', 25 * MIN, 'alex'], ['server.update', HOUR, 'sam'], ['server.backup.create', 3 * DAY, null], ['server.file.write', 4 * DAY, 'alex'], ['server.create', 12 * DAY, 'alex']
].map(([action, ago, who], i) => ({ id: `a${i}`, actorUsername: who, action, targetType: 'server', targetId: params.id, metadata: {}, createdAt: iso(ago as number) })));
const FILES: Record<string, string[]> = {
  '': ['plugins/', 'world/', 'logs/', 'server.properties', 'server.jar', 'eula.txt', 'bukkit.yml', 'world-backup.tar.gz', 'a-file-with-a-very-long-name-that-does-not-fit-into-the-column-of-the-list-on-a-phone.json'],
  plugins: ['LuckPerms/', 'LuckPerms-Bukkit-5.4.150.jar'],
  world: Array.from({ length: 60 }, (_, i) => `r.${i % 8}.${Math.floor(i / 8)}.mca`),
  'plugins/LuckPerms': ['config.yml']
};
r.get('/api/v1/servers/:id/files', ({ query }) => {
  const p = query.get('path') ?? '';
  if (query.get('raw')) {
    if (/\.(jar|gz|mca)$/.test(p)) throw new MockError(422, 'binary', 'This file is not text. Download it instead.');
    return { path: p, content: /\.ya?ml$/.test(p) ? 'settings:\n  allow-end: true\n  warn-on-overload: true\n' : 'motd=A Halcyon server\nmax-players=20\nonline-mode=true\ndifficulty=normal\n' };
  }
  return {
    path: p,
    entries: (FILES[p.replace(/\/+$/, '')] ?? []).map((f, i) => {
      const dir = f.endsWith('/');
      const name = f.replace('/', '');
      return { name, path: `${p}/${name}`.replace(/^\/+/, ''), isDir: dir, size: dir ? 0 : 1520 * (i + 1) ** 5, modified: iso((i + 1) * 9 * HOUR) };
    })
  };
});
for (const verb of ['mkdir', 'rename', 'extract', 'compress', 'upload']) r.post(`/api/v1/servers/:id/files/${verb}`, () => ({ ok: true }));
r.put('/api/v1/servers/:id/files', () => ({ ok: true }));
r.delete('/api/v1/servers/:id/files', () => undefined);
// API tokens (scoped, expiring): what the kit's ApiTokenManager talks to.
const tokens: any[] = [
  { id: 'tk1', subject: 'dev-alex', username: 'alex', groups: [], name: 'backup-script', tokenPrefix: 'kt_3f9a', scopes: ['server.view', 'server.backups.manage'], expiresAt: iso(-30 * DAY), lastUsedAt: iso(2 * HOUR), createdAt: iso(20 * DAY) },
  { id: 'tk2', subject: 'dev-alex', username: 'alex', groups: [], name: 'discord-bot', tokenPrefix: 'kt_81cd', scopes: null, expiresAt: null, lastUsedAt: null, createdAt: iso(3 * DAY) }
];
r.get('/api/v1/tokens', () => ({ tokens }));
r.post('/api/v1/tokens', ({ body }) => {
  const rec = { id: crypto.randomUUID(), subject: 'dev-alex', username: 'alex', groups: [], name: body?.name ?? 'token', tokenPrefix: 'kt_' + Math.random().toString(16).slice(2, 6), scopes: body?.scopes ?? null, expiresAt: body?.expiresInDays ? iso(-body.expiresInDays * DAY) : null, lastUsedAt: null, createdAt: iso() };
  tokens.unshift(rec);
  return { token: rec.tokenPrefix + '_' + crypto.randomUUID().replace(/-/g, ''), record: rec };
});
r.delete('/api/v1/tokens/:id', ({ params }) => {
  const i = tokens.findIndex((t) => t.id === params.id);
  if (i >= 0) tokens.splice(i, 1);
  return undefined;
});
r.get('/api/v1/rbac/permissions', () => ({
  groupPrefix: 'grp-halcyon-',
  permissions: [...SERVER_PERMS, 'node.select', 'templates.manage', 'tokens.manage'].map((key) => ({
    key,
    domain: key.split('.')[0]!.replace(/^\w/, (c) => c.toUpperCase()),
    label: key.replace(/[._]/g, ' '),
    description: '',
    access: /view|read|select/.test(key) ? 'read' : /manage|delete/.test(key) ? 'manage' : 'write'
  }))
}));
r.post('/api/v1/servers/:id/config/apply', () => ({ updated: ['server.properties'] }));

function consoleSocket(path: string, req: IncomingMessage, socket: Duplex): boolean {
  const m = path.match(/^\/api\/v1\/servers\/([^/]+)\/console$/);
  if (!m) return false;
  const s = servers.find((x) => x.id === m[1]) ?? crowd.find((x) => x.id === m[1]);
  if (!s) {
    socket.destroy();
    return true;
  }
  const ws = acceptWebSocket(req, socket);
  if (s.status === 'stopped' && !s.log.length) ws.send('[halcyon] console offline: server is stopped\n');
  else ws.send(s.log.slice(-200).join('\n') + '\n');
  if (s.status === 'stopped') ws.send('[halcyon] log stream ended.\n');
  s.sockets.add(ws);
  ws.onClose(() => s.sockets.delete(ws));
  ws.onMessage((cmd) => {
    const c = cmd.trim();
    if (!c || s.status !== 'running') return;
    emit(s, [c]);
    if (c === 'list') emit(s, [`[${now()} INFO]: There are 1 of a max of 20 players online: Steve`]);
    else if (c === 'stop') power(s, 'stop');
    else emit(s, [`[${now()} INFO]: Unknown or incomplete command, see below for error`]);
  });
  return true;
}

export function mockApi() {
  return mockPlugin('halcyon-mock', r, consoleSocket);
}
