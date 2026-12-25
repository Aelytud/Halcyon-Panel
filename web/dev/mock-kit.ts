/*
 * Tiny toolkit for the dev-only mock API (`npm run dev:mock`). Never part of a build: only
 * vite.config.ts imports it, and only in `--mode mock`. Shared by every Kronos app; keep the
 * copies in sync.
 */
import { createHash } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { Duplex } from 'node:stream';
import type { Plugin } from 'vite';

export type Params = Record<string, string>;
export interface Ctx {
  params: Params;
  query: URLSearchParams;
  body: any;
  /** Which situation to play, see `modesOf`. */
  modes: Set<string>;
}
export type Handler = (ctx: Ctx) => unknown | Promise<unknown>;

/** Thrown by handlers for an error response in problem+json shape. */
export class MockError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string
  ) {
    super(message);
  }
}

/**
 * Situations to look at, from the cookie `mock` (words joined with "+"), e.g. in the console:
 *   document.cookie = 'mock=slow+member'
 * slow: every answer takes 2.5 s. fail: every request but the sign-in fails. fail:backups: only
 * paths with that word fail. empty, many, member and more are up to the app's own handlers.
 */
function modesOf(req: IncomingMessage): Set<string> {
  const raw = /(?:^|;\s*)mock=([^;]+)/.exec(String(req.headers.cookie ?? ''))?.[1];
  return new Set(raw ? decodeURIComponent(raw).split('+') : []);
}
const failing = (modes: Set<string>, path: string) =>
  !/\/auth\/|\/access$/.test(path) && [...modes].some((m) => m === 'fail' || (m.startsWith('fail:') && path.includes(m.slice(5))));

/** Answer of a handler that is a page instead of JSON. */
export class MockHtml {
  constructor(public html: string) {}
}

/** Answer of a handler that stays open and sends server-sent events; returns its clean-up. */
export class MockEvents {
  constructor(public start: (send: (event: string, data: unknown) => void) => () => void) {}
}

export class MockRouter {
  private routes: { method: string; pattern: RegExp; keys: string[]; handler: Handler }[] = [];

  on(method: string, path: string, handler: Handler): this {
    const keys: string[] = [];
    const pattern = new RegExp('^' + path.replace(/:(\w+)/g, (_, k: string) => (keys.push(k), '([^/]+)')) + '/?$');
    this.routes.push({ method, pattern, keys, handler });
    return this;
  }
  get(p: string, h: Handler) { return this.on('GET', p, h); }
  post(p: string, h: Handler) { return this.on('POST', p, h); }
  put(p: string, h: Handler) { return this.on('PUT', p, h); }
  patch(p: string, h: Handler) { return this.on('PATCH', p, h); }
  delete(p: string, h: Handler) { return this.on('DELETE', p, h); }

  async handle(req: IncomingMessage, res: ServerResponse): Promise<boolean> {
    const url = new URL(req.url ?? '/', 'http://mock');
    const method = req.method ?? 'GET';
    const modes = modesOf(req);
    if (modes.has('slow')) await new Promise((done) => setTimeout(done, 2500));
    if (failing(modes, url.pathname)) {
      send(res, 503, { type: 'about:blank', status: 503, code: 'unavailable', title: 'Service unavailable', detail: 'The Kubernetes API does not answer (connection refused).' });
      return true;
    }
    for (const r of this.routes) {
      if (r.method !== method) continue;
      const m = url.pathname.match(r.pattern);
      if (!m) continue;
      const params: Params = {};
      r.keys.forEach((k, i) => (params[k] = decodeURIComponent(m[i + 1] ?? '')));
      const body = method === 'GET' || method === 'DELETE' ? undefined : await readBody(req);
      try {
        const out = await r.handler({ params, query: url.searchParams, body, modes });
        if (out instanceof MockEvents) {
          res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache' });
          const stop = out.start((event, data) => res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`));
          req.on('close', stop);
        } else if (out instanceof MockHtml) {
          res.setHeader('Content-Type', 'text/html; charset=utf-8');
          res.end(out.html);
        } else if (out === undefined || out === null) {
          res.statusCode = 204;
          res.end();
        } else {
          send(res, 200, out);
        }
      } catch (err) {
        if (err instanceof MockError) send(res, err.status, { type: 'about:blank', status: err.status, code: err.code, title: err.message, detail: err.message });
        else send(res, 500, { status: 500, code: 'mock_error', detail: String(err) });
      }
      return true;
    }
    return false;
  }
}

function send(res: ServerResponse, status: number, body: unknown): void {
  res.statusCode = status;
  if (Buffer.isBuffer(body)) { res.setHeader('Content-Type', 'image/webp'); res.end(body); return; }
  res.setHeader('Content-Type', status >= 400 ? 'application/problem+json' : 'application/json');
  res.end(JSON.stringify(body));
}

async function readBody(req: IncomingMessage): Promise<any> {
  const chunks: Buffer[] = [];
  for await (const c of req) chunks.push(c as Buffer);
  const raw = Buffer.concat(chunks);
  const type = String(req.headers['content-type'] ?? '');
  if (!raw.length) return undefined;
  if (type.includes('json')) {
    try {
      return JSON.parse(raw.toString('utf8'));
    } catch {
      return undefined;
    }
  }
  return raw;
}

/** Signed-in dev user with every permission; the shape of `/api/v1/auth/me`. */
export function devUser(extra: Partial<Record<string, unknown>> = {}) {
  return {
    subject: 'dev-alex',
    username: 'alex',
    displayName: 'Alex',
    email: 'alex@example.test',
    groups: ['admins'],
    roles: ['admin'],
    permissions: ['*'],
    method: 'local',
    ...extra
  };
}

/** `/api/v1/auth/*` and the shared RBAC endpoints, enough for the shell and the login page. */
export function authRoutes(r: MockRouter): void {
  r.get('/api/v1/auth/config', () => ({ methods: [{ kind: 'local' }, { kind: 'dev' }] }));
  r.get('/api/v1/auth/me', ({ modes }) => (modes.has('member') ? devUser({ username: 'sam', displayName: 'Sam', groups: ['friends'], roles: [], permissions: [] }) : devUser()));
  r.post('/api/v1/auth/login', () => devUser());
  r.post('/api/v1/auth/logout', () => ({ redirectUrl: '/login' }));
  r.get('/api/v1/rbac/groups', () => ({ groups: [], groupPrefix: 'grp-', adminGroups: [] }));
}

/** An open server-side WebSocket: text frames only, enough for log streams. */
export interface MockSocket {
  send(text: string): void;
  close(): void;
  onMessage(cb: (text: string) => void): void;
  onClose(cb: () => void): void;
  readonly open: boolean;
}

/** Accepts the WebSocket upgrade by hand (RFC 6455), so the mock needs no `ws` package. */
export function acceptWebSocket(req: IncomingMessage, socket: Duplex): MockSocket {
  const key = String(req.headers['sec-websocket-key'] ?? '');
  const accept = createHash('sha1').update(key + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  socket.write(['HTTP/1.1 101 Switching Protocols', 'Upgrade: websocket', 'Connection: Upgrade', `Sec-WebSocket-Accept: ${accept}`, '', ''].join('\r\n'));
  let open = true;
  const msgCbs: ((t: string) => void)[] = [];
  const closeCbs: (() => void)[] = [];
  let buf = Buffer.alloc(0);
  const finish = () => {
    if (!open) return;
    open = false;
    closeCbs.forEach((cb) => cb());
  };
  socket.on('data', (chunk: Buffer) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.length >= 2) {
      const op = buf[0]! & 0x0f;
      let len = buf[1]! & 0x7f;
      let off = 2;
      if (len === 126) { len = buf.readUInt16BE(2); off = 4; }
      else if (len === 127) { len = Number(buf.readBigUInt64BE(2)); off = 10; }
      const masked = (buf[1]! & 0x80) !== 0;
      const total = off + (masked ? 4 : 0) + len;
      if (buf.length < total) return;
      const mask = masked ? buf.subarray(off, off + 4) : null;
      const data = Buffer.from(buf.subarray(off + (masked ? 4 : 0), total));
      if (mask) for (let i = 0; i < data.length; i++) data[i]! ^= mask[i % 4]!;
      buf = buf.subarray(total);
      if (op === 0x8) { socket.end(); finish(); return; }
      if (op === 0x1) msgCbs.forEach((cb) => cb(data.toString('utf8')));
    }
  });
  socket.on('close', finish);
  socket.on('error', finish);
  return {
    get open() { return open; },
    send(text: string) {
      if (!open) return;
      const payload = Buffer.from(text, 'utf8');
      const head = payload.length < 126 ? Buffer.from([0x81, payload.length]) : payload.length < 65536 ? Buffer.from([0x81, 126, payload.length >> 8, payload.length & 0xff]) : (() => { const h = Buffer.alloc(10); h[0] = 0x81; h[1] = 127; h.writeBigUInt64BE(BigInt(payload.length), 2); return h; })();
      socket.write(Buffer.concat([head, payload]));
    },
    close() {
      if (!open) return;
      socket.write(Buffer.from([0x88, 0]));
      socket.end();
      finish();
    },
    onMessage(cb) { msgCbs.push(cb); },
    onClose(cb) { closeCbs.push(cb); }
  };
}

/** The Vite plugin: serves `router`, plus optional WebSocket upgrades under /api. */
export function mockPlugin(name: string, router: MockRouter, ws?: (path: string, req: IncomingMessage, socket: Duplex) => boolean): Plugin {
  return {
    name,
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        if (!req.url?.startsWith('/api/')) return next();
        void router.handle(req, res).then((hit) => {
          if (!hit) {
            res.statusCode = 404;
            res.setHeader('Content-Type', 'application/problem+json');
            res.end(JSON.stringify({ status: 404, code: 'not_found', detail: `mock: no route for ${req.method} ${req.url}` }));
          }
        });
      });
      if (ws) {
        server.httpServer?.on('upgrade', (req: IncomingMessage, socket: Duplex) => {
          const path = new URL(req.url ?? '/', 'http://mock').pathname;
          if (path.startsWith('/api/')) ws(path, req, socket);
        });
      }
      server.config.logger.info(`  ➜  ${name}: fake API active (dev only, see dev/mock-api.ts)`);
    }
  };
}

export const iso = (msAgo = 0) => new Date(Date.now() - msAgo).toISOString();
export const MIN = 60_000;
export const HOUR = 60 * MIN;
export const DAY = 24 * HOUR;
