/**
 * TEMPORARY mock backend for local UI work (see DataSourceBanner): game servers on a
 * three-node k3s cluster, templates, files, sub-user grants, a simulated console and
 * resource stats. State lives in memory until reload.
 */
import { mockError, mockUtil, type MockHandler } from '@aelytud/kronos-ui';
import type {
  Access,
  ClusterNode,
  FileEntry,
  GameTemplateSpec,
  Group,
  Server,
  TemplateRecord,
  UserSummary
} from '../types/halcyon.js';

const now = () => new Date().toISOString();

function template(id: string, name: string, category: string, image: string, cmd: string, port: number, vars: [string, string, string, string][], mem = '4Gi', cpu = '2000m'): TemplateRecord {
  const spec: GameTemplateSpec = {
    apiVersion: 'halcyon.dev/v1',
    kind: 'GameTemplate',
    metadata: { id, name, category, source: 'builtin', description: `${name} dedicated server` },
    spec: {
      runtime: 'k8s-pod',
      image: { default: image, alternatives: [image.replace(/:.*/, ':latest')] },
      startup: { command: cmd },
      ports: [{ name: 'game', port, protocol: category === 'Survival' ? 'UDP' : 'TCP', exposure: 'loadbalancer' }],
      storage: { storageClass: 'longhorn', sizeGi: 20, mountPath: '/data' },
      resources: { requests: { cpu: '500m', memory: '1Gi' }, limits: { cpu, memory: mem } },
      variables: vars.map(([key, label, def, description]) => ({ key, label, description, default: def, rules: 'required|string', userEditable: true }))
    }
  };
  const yamlSpec = `apiVersion: halcyon.dev/v1\nkind: GameTemplate\nmetadata:\n  id: ${id}\n  name: ${name}\n  category: ${category}\nspec:\n  runtime: k8s-pod\n  image:\n    default: ${image}\n  startup:\n    command: ${cmd}\n  ports:\n    - name: game\n      port: ${port}\n  resources:\n    limits:\n      cpu: ${cpu}\n      memory: ${mem}\n`;
  return { id, slug: id, name, category, source: 'builtin', yamlSpec, spec, createdAt: mockUtil.ago(60 * 86_400_000), updatedAt: mockUtil.ago(5 * 86_400_000) };
}

const templates: TemplateRecord[] = [
  template('paper', 'Minecraft Paper', 'Minecraft', 'ghcr.io/pterodactyl/yolks:java_21', 'java -Xms128M -Xmx{{SERVER_MEMORY}}M -jar {{SERVER_JARFILE}}', 25565, [
    ['SERVER_JARFILE', 'Server jar file', 'server.jar', 'The name of the server jar to run.'],
    ['MINECRAFT_VERSION', 'Minecraft version', '1.21.4', 'Version to download on install, or latest.'],
    ['MAX_PLAYERS', 'Max players', '20', 'Player slots.'],
    ['MOTD', 'Message of the day', 'A Halcyon server', 'Shown in the server list.']
  ], '6Gi'),
  template('valheim', 'Valheim', 'Survival', 'lloesche/valheim-server:latest', './valheim_server.x86_64 -name "{{SERVER_NAME}}" -port 2456 -world {{WORLD}}', 2456, [
    ['SERVER_NAME', 'Server name', 'Halcyon Valheim', 'Name in the server browser.'],
    ['WORLD', 'World name', 'Dedicated', 'World save to load.'],
    ['SERVER_PASS', 'Password', 'changeme', 'At least 5 characters.']
  ], '8Gi', '4000m'),
  template('factorio', 'Factorio', 'Automation', 'factoriotools/factorio:stable', './bin/x64/factorio --start-server-load-latest', 34197, [
    ['SAVE_NAME', 'Save name', 'world', 'Save file to load.'],
    ['MAX_SLOTS', 'Max players', '10', 'Player slots.']
  ]),
  template('cs2', 'Counter-Strike 2', 'Shooter', 'joedwards32/cs2:latest', './game/bin/linuxsteamrt64/cs2 -dedicated +map {{MAP}}', 27015, [
    ['MAP', 'Start map', 'de_dust2', 'Map to start on.'],
    ['RCON_PASSWORD', 'RCON password', 'hunter2', 'Remote console password.']
  ], '4Gi', '4000m')
];

const nodes: ClusterNode[] = [
  { name: 'k3s-node-01', ready: true, roles: ['control-plane', 'worker'], labels: { 'topology.kubernetes.io/zone': 'rack-a' }, cpuCapacity: '16', memoryCapacity: '64Gi', kubeletVersion: 'v1.31.4+k3s1', osImage: 'Debian GNU/Linux 12' },
  { name: 'k3s-node-02', ready: true, roles: ['worker'], labels: { 'topology.kubernetes.io/zone': 'rack-a' }, cpuCapacity: '12', memoryCapacity: '48Gi', kubeletVersion: 'v1.31.4+k3s1', osImage: 'Debian GNU/Linux 12' },
  { name: 'k3s-node-03', ready: false, roles: ['worker'], labels: { 'topology.kubernetes.io/zone': 'rack-b' }, cpuCapacity: '8', memoryCapacity: '32Gi', kubeletVersion: 'v1.31.2+k3s1', osImage: 'Debian GNU/Linux 12' }
];

const users: UserSummary[] = [
  { id: 'u-elia', username: 'elia', displayName: 'Elia', email: null },
  { id: 'u-mara', username: 'mara', displayName: 'Mara', email: null },
  { id: 'u-jonas', username: 'jonas', displayName: 'Jonas', email: null }
];
const groups: Group[] = [
  { id: 'g-friends', authentikGroupName: 'grp-halcyon-friends', displayName: 'Friends', syncedAt: now() },
  { id: 'g-mods', authentikGroupName: 'grp-halcyon-mods', displayName: 'Moderators', syncedAt: now() }
];

function makeServer(id: string, name: string, tpl: TemplateRecord, status: Server['status'], node: string | null, ip: string | null, owner = 'elia'): Server {
  const p = tpl.spec.spec.ports[0]!;
  return {
    id,
    name,
    slug: id,
    templateId: tpl.id,
    templateSlug: tpl.slug,
    runtime: 'k8s-pod',
    ownerType: 'user',
    ownerUserId: 'u-' + owner,
    ownerName: owner,
    preferredNode: node,
    schedulingMode: 'preferred',
    k8sNamespace: 'halcyon-games',
    storageClass: 'longhorn',
    storageSizeGi: tpl.id === 'valheim' ? 30 : 20,
    envVars: Object.fromEntries(tpl.spec.spec.variables.map((v) => [v.key, v.default])),
    resourceLimits: { cpuRequest: '500m', memoryRequest: '1Gi', cpuLimit: tpl.spec.spec.resources.limits.cpu, memoryLimit: tpl.spec.spec.resources.limits.memory },
    status,
    activeNode: status === 'stopped' ? null : node,
    ports: [{ id: `${id}-p1`, serverId: id, name: p.name, port: p.port, protocol: p.protocol, exposure: p.exposure, externalIp: ip, externalPort: p.port }],
    createdAt: mockUtil.ago(20 * 86_400_000),
    updatedAt: mockUtil.ago(3_600_000),
    clusterWarning: null
  };
}

let servers: Server[] = [
  makeServer('mc-survival', 'mc-survival', templates[0]!, 'running', 'k3s-node-01', '10.0.30.21'),
  makeServer('mc-creative', 'mc-creative', templates[0]!, 'stopped', 'k3s-node-02', '10.0.30.22', 'mara'),
  makeServer('valheim-vikings', 'valheim-vikings', templates[1]!, 'running', 'k3s-node-02', '10.0.30.23'),
  makeServer('factorio-megabase', 'factorio-megabase', templates[2]!, 'degraded', 'k3s-node-01', '10.0.30.24', 'jonas'),
  makeServer('cs2-scrims', 'cs2-scrims', templates[3]!, 'failed', 'k3s-node-03', null)
];
servers[3]!.clusterWarning = 'Readiness probe failed 3 times in the last 10 minutes.';
servers[4]!.clusterWarning = 'Pod cannot be scheduled: node k3s-node-03 is NotReady.';

// --- Files ------------------------------------------------------------------
interface Tree {
  [name: string]: string | Tree;
}
const PROPS = `#Minecraft server properties\nserver-port=25565\nmotd=A Halcyon server\nmax-players=20\ndifficulty=normal\ngamemode=survival\npvp=true\nview-distance=12\nwhite-list=false\nonline-mode=true\n`;
const files: Record<string, Tree> = {};
function filesFor(id: string): Tree {
  files[id] ??= {
    'server.properties': PROPS,
    'eula.txt': 'eula=true\n',
    'ops.json': JSON.stringify([{ uuid: '069a79f4-44e9-4726-a5be-fca90e38aaf5', name: 'elia', level: 4 }], null, 2),
    'bukkit.yml': 'settings:\n  allow-end: true\n  warn-on-overload: true\nspawn-limits:\n  monsters: 70\n  animals: 10\n',
    logs: { 'latest.log': '[12:00:01 INFO]: Starting minecraft server version 1.21.4\n', '2026-12-11-1.log.gz': '' },
    plugins: { 'EssentialsX.jar': '', LuckPerms: { 'config.yml': 'storage-method: h2\nserver: survival\n' } },
    world: { 'level.dat': '', region: { 'r.0.0.mca': '', 'r.0.-1.mca': '' } }
  };
  return files[id]!;
}
function walk(id: string, path: string): Tree | string | undefined {
  let node: Tree | string = filesFor(id);
  for (const part of path.split('/').filter(Boolean)) {
    if (typeof node === 'string') return undefined;
    node = node[part] as Tree | string;
    if (node === undefined) return undefined;
  }
  return node;
}
function sizeOf(v: string | Tree): number {
  return typeof v === 'string' ? (v.length || 2_400_000 + v.length) : 0;
}

// --- Grants -------------------------------------------------------------------
const grants: Record<string, { id: string; principalType: 'user' | 'group'; principalId: string; principalName: string; permissions: string[] }[]> = {
  'mc-survival': [
    { id: 'gr-1', principalType: 'user', principalId: 'u-mara', principalName: 'mara', permissions: ['server.view', 'server.console.read', 'server.console.write', 'server.power'] },
    { id: 'gr-2', principalType: 'group', principalId: 'g-friends', principalName: 'grp-halcyon-friends', permissions: ['server.view', 'server.console.read'] }
  ]
};

// --- Stats ---------------------------------------------------------------------
const startedAt: Record<string, number> = { 'mc-survival': Date.now() - 26 * 3_600_000, 'valheim-vikings': Date.now() - 3 * 3_600_000, 'factorio-megabase': Date.now() - 50 * 60_000 };
function stats(s: Server) {
  const running = s.status === 'running' || s.status === 'degraded';
  const cpuLimitM = s.resourceLimits.cpuLimit.endsWith('m') ? parseInt(s.resourceLimits.cpuLimit) : parseFloat(s.resourceLimits.cpuLimit) * 1000;
  const memLimitB = parseInt(s.resourceLimits.memoryLimit) * 1024 ** 3;
  const wobble = (base: number, spread: number) => Math.max(0, base + (Math.random() - 0.5) * spread);
  return running
    ? {
        available: true,
        cpuMillicores: Math.round(wobble(cpuLimitM * (s.id.startsWith('factorio') ? 0.8 : 0.2), cpuLimitM * 0.1)),
        memoryBytes: Math.round(wobble(memLimitB * 0.55, memLimitB * 0.05)),
        restartCount: s.status === 'degraded' ? 3 : 0,
        startedAt: new Date(startedAt[s.id] ?? Date.now() - 600_000).toISOString()
      }
    : { available: false, message: 'Not running', restartCount: 0 };
}

// --- Backups, schedules, mods, activity ----------------------------------------------
type Rec = Record<string, unknown> & { id: string };
const backups: Record<string, Rec[]> = {
  'mc-survival': [
    { id: 'bk-1', serverId: 'mc-survival', name: 'nightly-2026-12-12', backend: 'snapshot', snapshotName: 'mc-survival-1212', sizeBytes: 3_400_000_000, status: 'ready', createdAt: mockUtil.ago(26 * 3_600_000) },
    { id: 'bk-2', serverId: 'mc-survival', name: 'before-1.21.4', backend: 'snapshot', snapshotName: 'mc-survival-pre', sizeBytes: 3_100_000_000, status: 'ready', createdAt: mockUtil.ago(6 * 86_400_000) }
  ]
};
const schedules: Record<string, Rec[]> = {
  'mc-survival': [
    { id: 'sc-1', serverId: 'mc-survival', name: 'Nightly backup', cronExpr: '0 4 * * *', action: 'backup', payload: {}, enabled: true, lastRunAt: mockUtil.ago(20 * 3_600_000), createdAt: mockUtil.ago(30 * 86_400_000) },
    { id: 'sc-2', serverId: 'mc-survival', name: 'Restart warning', cronExpr: '55 5 * * 1', action: 'command', payload: { command: 'say Restart in 5 minutes' }, enabled: false, lastRunAt: null, createdAt: mockUtil.ago(9 * 86_400_000) }
  ]
};
const audit = (id: string) => [
  { id: 'a1', actorUsername: 'elia', action: 'server.power.restart', targetType: 'server', targetId: id, metadata: {}, createdAt: mockUtil.ago(3 * 3_600_000) },
  { id: 'a2', actorUsername: null, action: 'server.backup.create', targetType: 'server', targetId: id, metadata: {}, createdAt: mockUtil.ago(20 * 3_600_000) },
  { id: 'a3', actorUsername: 'mara', action: 'server.files.write', targetType: 'server', targetId: id, metadata: { path: 'server.properties' }, createdAt: mockUtil.ago(2 * 86_400_000) }
];

function server(id: string): Server {
  return servers.find((s) => s.id === id) ?? mockError(404, `Server ${id} not found`);
}

export const halcyonMock: Record<string, MockHandler> = {
  'GET /access': (): Access => ({ userId: 'u-elia', groupIds: [], groupNames: ['grp-admins'], roleNames: ['admin'], permissions: ['*'], isAdmin: true }),
  'GET /nodes': () => ({ clusterConnected: true, message: null, nodes }),
  'GET /servers': () => servers,
  'POST /servers': ({ body }) => {
    const b = body as Record<string, unknown>;
    const name = String(b.name ?? '').trim();
    if (!name) mockError(422, 'Name is required', [{ field: 'name', message: 'Required' }]);
    if (servers.some((s) => s.slug === name)) mockError(409, `A server named ${name} already exists`, [{ field: 'name', message: 'Already taken' }]);
    const tpl = templates.find((t) => t.slug === b.templateSlug || t.id === b.templateId) ?? templates[0]!;
    const s = makeServer(name, name, tpl, (b.startOnCreate ?? b.startImmediately) ? 'starting' : 'stopped', (b.preferredNode as string) || 'k3s-node-01', '10.0.30.' + (30 + servers.length));
    if (b.envVars) s.envVars = { ...s.envVars, ...(b.envVars as Record<string, string>) };
    servers = [...servers, s];
    if ((b.startOnCreate ?? b.startImmediately)) setTimeout(() => ((s.status = 'running'), (s.activeNode = s.preferredNode), (startedAt[s.id] = Date.now())), 4000);
    return s;
  },
  'GET /servers/:id': ({ params }) => server(params.id!),
  'PATCH /servers/:id': ({ params, body }) => {
    const s = server(params.id!);
    Object.assign(s, body, { updatedAt: now() });
    return s;
  },
  'DELETE /servers/:id': ({ params }) => {
    servers = servers.filter((s) => s.id !== params.id);
  },
  'GET /servers/:id/stats': ({ params }) => stats(server(params.id!)),
  'POST /servers/:id/power': ({ params, body }) => {
    const s = server(params.id!);
    const action = (body as { action: string }).action;
    if (action === 'start' || action === 'restart') {
      s.status = 'starting';
      s.activeNode = s.preferredNode ?? 'k3s-node-01';
      setTimeout(() => {
        s.status = 'running';
        startedAt[s.id] = Date.now();
      }, 3500);
    } else {
      s.status = 'stopped';
      s.activeNode = null;
      delete startedAt[s.id];
    }
    return s;
  },
  'GET /servers/:id/yaml': ({ params }) => {
    const s = server(params.id!);
    return { yaml: `apiVersion: apps/v1\nkind: StatefulSet\nmetadata:\n  name: ${s.slug}\n  namespace: ${s.k8sNamespace}\nspec:\n  replicas: ${s.status === 'stopped' ? 0 : 1}\n  template:\n    spec:\n      containers:\n        - name: game\n          resources:\n            limits:\n              cpu: ${s.resourceLimits.cpuLimit}\n              memory: ${s.resourceLimits.memoryLimit}\n          env:\n${Object.entries(s.envVars).map(([k, v]) => `            - name: ${k}\n              value: "${v}"`).join('\n')}\n` };
  },
  'GET /servers/:id/files': ({ params, query }) => {
    const path = (query.get('path') ?? '').replace(/^\/+/, '');
    const node = walk(params.id!, path);
    if (node === undefined) mockError(404, `No such file: /${path}`);
    if (query.get('raw') === 'true') {
      if (typeof node !== 'string') mockError(400, 'Is a directory');
      return { path, content: node };
    }
    if (typeof node === 'string') mockError(400, 'Not a directory');
    const entries: FileEntry[] = Object.entries(node).map(([name, v]) => ({ name, path: path ? `${path}/${name}` : name, isDir: typeof v !== 'string', size: sizeOf(v), modified: mockUtil.ago((name.length * 7919) % 9_000_000) }));
    return { path, entries };
  },
  'PUT /servers/:id/files': ({ params, body }) => {
    const b = body as { path: string; content: string };
    const parts = b.path.split('/').filter(Boolean);
    const name = parts.pop()!;
    const dir = walk(params.id!, parts.join('/'));
    if (!dir || typeof dir === 'string') mockError(404, 'Folder not found');
    dir[name] = b.content;
    return { path: b.path };
  },
  'DELETE /servers/:id/files': ({ params, query }) => {
    const parts = (query.get('path') ?? '').split('/').filter(Boolean);
    const name = parts.pop()!;
    const dir = walk(params.id!, parts.join('/'));
    if (dir && typeof dir !== 'string') delete dir[name];
  },
  'POST /servers/:id/files/mkdir': ({ params, body }) => {
    const parts = (body as { path: string }).path.split('/').filter(Boolean);
    const name = parts.pop()!;
    const dir = walk(params.id!, parts.join('/'));
    if (!dir || typeof dir === 'string') mockError(404, 'Folder not found');
    dir[name] = {};
    return { ok: true };
  },
  'POST /servers/:id/files/rename': ({ params, body }) => {
    const b = body as { from: string; to: string };
    const from = b.from.split('/').filter(Boolean);
    const fromName = from.pop()!;
    const src = walk(params.id!, from.join('/'));
    const to = b.to.split('/').filter(Boolean);
    const toName = to.pop()!;
    const dst = walk(params.id!, to.join('/'));
    if (!src || typeof src === 'string' || !dst || typeof dst === 'string' || !(fromName in src)) mockError(404, 'Not found');
    dst[toName] = src[fromName]!;
    delete src[fromName];
    return { ok: true };
  },
  'POST /servers/:id/files/compress': ({ params, body }) => {
    const parts = (body as { dest: string }).dest.split('/').filter(Boolean);
    const name = parts.pop()!;
    const dir = walk(params.id!, parts.join('/'));
    if (dir && typeof dir !== 'string') dir[name] = 'PK (mock archive)';
    return { ok: true };
  },
  'POST /servers/:id/files/extract': () => ({ ok: true }),
  'GET /servers/:id/backups': ({ params }) => backups[params.id!] ?? [],
  'POST /servers/:id/backups': ({ params, body }) => {
    const b: Rec = { id: mockUtil.id('bk-'), serverId: params.id!, name: (body as { name?: string }).name || `manual-${new Date().toISOString().slice(0, 10)}`, backend: 'snapshot', sizeBytes: null, status: 'pending', createdAt: now() };
    (backups[params.id!] ??= []).unshift(b);
    setTimeout(() => Object.assign(b, { status: 'ready', sizeBytes: 3_200_000_000 }), 4000);
    return b;
  },
  'DELETE /servers/:id/backups/:bid': ({ params }) => {
    backups[params.id!] = (backups[params.id!] ?? []).filter((b) => b.id !== params.bid);
  },
  'GET /servers/:id/schedules': ({ params }) => schedules[params.id!] ?? [],
  'POST /servers/:id/schedules': ({ params, body }) => {
    const sc: Rec = { id: mockUtil.id('sc-'), serverId: params.id!, lastRunAt: null, createdAt: now(), ...(body as object) };
    (schedules[params.id!] ??= []).push(sc);
    return sc;
  },
  'PATCH /servers/:id/schedules/:sid': ({ params, body }) => {
    const sc = (schedules[params.id!] ?? []).find((x) => x.id === params.sid) ?? mockError(404, 'Schedule not found');
    return Object.assign(sc, body as object);
  },
  'DELETE /servers/:id/schedules/:sid': ({ params }) => {
    schedules[params.id!] = (schedules[params.id!] ?? []).filter((x) => x.id !== params.sid);
  },
  'GET /servers/:id/mods': ({ params }) => {
    const out: { name: string; path: string; size: number; modified: string }[] = [];
    for (const folder of ['mods', 'plugins']) {
      const dir = walk(params.id!, folder);
      if (dir && typeof dir !== 'string') for (const [name, v] of Object.entries(dir)) if (typeof v === 'string' && /\.(jar|zip)$/.test(name)) out.push({ name, path: `${folder}/${name}`, size: sizeOf(v), modified: mockUtil.ago(name.length * 3_600_000) });
    }
    return out;
  },
  'DELETE /servers/:id/mods/:name': ({ params }) => {
    for (const folder of ['mods', 'plugins']) {
      const dir = walk(params.id!, folder);
      if (dir && typeof dir !== 'string') delete dir[params.name!];
    }
  },
  'GET /servers/:id/audit-logs': ({ params }) => audit(params.id!),
  'POST /servers/:id/config/apply': () => ({ updated: ['server.properties'] }),
  'POST /servers/:id/reinstall': ({ params }) => server(params.id!),
  'POST /servers/:id/ports': ({ params, body }) => {
    const s = server(params.id!);
    const b = body as { name: string; port: number; protocol: 'TCP' | 'UDP'; exposure: string };
    const p = { id: mockUtil.id('pt-'), serverId: s.id, name: b.name, port: b.port, protocol: b.protocol, exposure: b.exposure, externalIp: b.exposure === 'internal' ? null : s.ports[0]?.externalIp ?? null, externalPort: b.port };
    s.ports = [...s.ports, p as unknown as Server['ports'][number]];
    return p;
  },
  'DELETE /servers/:id/ports/:pid': ({ params }) => {
    const s = server(params.id!);
    s.ports = s.ports.filter((p) => p.id !== params.pid);
  },
  'GET /servers/:id/permissions': ({ params }) => grants[params.id!] ?? [],
  'POST /servers/:id/permissions': ({ params, body }) => {
    const b = body as { principalType: 'user' | 'group'; principalId: string; permissions: string[] };
    const list = (grants[params.id!] ??= []);
    const name = b.principalType === 'user' ? (users.find((u) => u.id === b.principalId)?.username ?? b.principalId) : (groups.find((g) => g.id === b.principalId)?.authentikGroupName ?? b.principalId);
    const existing = list.find((g) => g.principalId === b.principalId);
    if (existing) existing.permissions = b.permissions;
    else list.push({ id: mockUtil.id('gr-'), principalType: b.principalType, principalId: b.principalId, principalName: name, permissions: b.permissions });
    return { ok: true };
  },
  'DELETE /servers/:id/permissions/:grant': ({ params }) => {
    grants[params.id!] = (grants[params.id!] ?? []).filter((g) => g.id !== params.grant);
  },
  'GET /templates': () => templates,
  'POST /templates': ({ body }) => {
    const b = body as { yaml?: string; yamlSpec?: string };
    const t = template(mockUtil.id('tpl-'), 'Imported template', 'Custom', 'ghcr.io/example/game:latest', './start.sh', 27015, []);
    t.yamlSpec = b.yaml ?? b.yamlSpec ?? t.yamlSpec;
    templates.push(t);
    return t;
  },
  'POST /templates/import/pterodactyl': ({ body }) => {
    let egg: { name?: string; docker_images?: Record<string, string>; startup?: string; description?: string } = {};
    try {
      egg = JSON.parse((body as { eggJson?: string }).eggJson ?? '{}');
    } catch {
      mockError(422, 'This is not valid JSON. Export the egg from Pterodactyl and paste the whole file.');
    }
    if (!egg.name) mockError(422, 'The egg has no name. Is this a Pterodactyl egg export?');
    const image = Object.values(egg.docker_images ?? {})[0] ?? 'ghcr.io/pterodactyl/yolks:debian';
    const t = template(mockUtil.id('egg-'), egg.name, 'Imported', image, egg.startup ?? './start.sh', 27015, []);
    t.source = 'pterodactyl';
    t.spec.metadata.source = 'pterodactyl';
    if (egg.description) t.spec.metadata.description = egg.description;
    templates.push(t);
    return t;
  },
  'DELETE /templates/:id': ({ params }) => {
    templates.splice(templates.findIndex((t) => t.id === params.id), 1);
  },
  'GET /rbac/users': () => users,
  'GET /rbac/synced-groups': () => groups,
  'GET /rbac/permissions': () => ({
    groupPrefix: 'grp-halcyon-',
    permissions: [
      ['server.view', 'Servers', 'View servers', 'read'],
      ['server.create', 'Servers', 'Create servers', 'manage'],
      ['server.power', 'Servers', 'Start, stop and restart', 'write'],
      ['server.console.read', 'Console', 'Read the console', 'read'],
      ['server.console.write', 'Console', 'Send console commands', 'write'],
      ['server.files.read', 'Files', 'Browse files', 'read'],
      ['server.files.write', 'Files', 'Edit and delete files', 'write'],
      ['server.config.edit', 'Servers', 'Change startup and resources', 'manage'],
      ['server.delete', 'Servers', 'Delete servers', 'manage'],
      ['templates.manage', 'Templates', 'Create and import templates', 'manage'],
      ['rbac.manage', 'Access', 'Edit access groups', 'manage']
    ].map(([key, domain, label, access]) => ({ key, domain, label, description: label, access }))
  }),
  'GET /rbac/groups': () => ({ groupPrefix: 'grp-halcyon-', adminGroups: ['grp-admins'], groups: [{ name: 'grp-admins', description: 'Full access', permissions: ['*'], builtin: true, autoDiscovered: false, updatedAt: now() }, { name: 'grp-halcyon-friends', description: 'Play and watch', permissions: ['server.view', 'server.console.read'], builtin: false, autoDiscovered: false, updatedAt: now() }] }),
  'PUT /rbac/groups/:name': ({ params, body }) => ({ name: params.name, ...(body as object), builtin: false, autoDiscovered: false, updatedAt: now() }),
  'DELETE /rbac/groups/:name': () => ({ deleted: true })
};

// --- Console -------------------------------------------------------------------
const BOOT = [
  '\x1b[33mcontainer@halcyon~\x1b[0m Server marked as starting...',
  '[12:00:01 INFO]: Starting minecraft server version 1.21.4',
  '[12:00:01 INFO]: Loading properties',
  '[12:00:02 INFO]: Default game type: SURVIVAL',
  '[12:00:03 INFO]: Preparing level "world"',
  '[12:00:06 INFO]: Preparing spawn area: 84%',
  '[12:00:07 INFO]: \x1b[32mDone (5.912s)! For help, type "help"\x1b[0m'
];
const CHATTER = [
  '[INFO]: mara joined the game',
  '[INFO]: <mara> anyone up for the nether?',
  '[INFO]: jonas[/10.0.40.12:51234] logged in with entity id 412',
  '[WARN]: Can\'t keep up! Is the server overloaded? Running 2134ms or 42 ticks behind',
  '[INFO]: Saving the game (this may take a moment!)',
  '[INFO]: Saved the game'
];

/** A fake console socket with the WebSocket surface the page uses. */
export class MockConsole {
  readyState = 0;
  onopen: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onmessage: ((ev: { data: string }) => void) | null = null;
  #timer = 0;
  #i = 0;

  constructor(readonly serverId: string) {
    setTimeout(() => {
      this.readyState = 1;
      this.onopen?.();
      const s = servers.find((x) => x.id === serverId);
      if (s && s.status !== 'stopped') BOOT.forEach((l, i) => setTimeout(() => this.#emit(l), i * 120));
      else this.#emit('\x1b[33mcontainer@halcyon~\x1b[0m Server is offline.');
      this.#timer = window.setInterval(() => {
        const st = servers.find((x) => x.id === serverId)?.status;
        if (st === 'running') this.#emit(`[${new Date().toTimeString().slice(0, 8)} ${CHATTER[this.#i++ % CHATTER.length]}`);
      }, 4500);
    }, 250);
  }

  #emit(line: string): void {
    this.onmessage?.({ data: line });
  }

  send(cmd: string): void {
    const t = new Date().toTimeString().slice(0, 8);
    if (cmd === 'list') this.#emit(`[${t} INFO]: There are 3 of a max of 20 players online: elia, mara, jonas`);
    else if (cmd.startsWith('say ')) this.#emit(`[${t} INFO]: [Server] ${cmd.slice(4)}`);
    else if (cmd === 'help') this.#emit(`[${t} INFO]: list, say <msg>, save-all, stop, tps`);
    else if (cmd === 'tps') this.#emit(`[${t} INFO]: \x1b[32mTPS from last 1m, 5m, 15m: 19.98, 19.97, 19.99\x1b[0m`);
    else if (cmd === 'save-all') this.#emit(`[${t} INFO]: Saved the game`);
    else this.#emit(`[${t} INFO]: Unknown command. Type "help" for help.`);
  }

  close(): void {
    window.clearInterval(this.#timer);
    this.readyState = 3;
    this.onclose?.();
  }
}
