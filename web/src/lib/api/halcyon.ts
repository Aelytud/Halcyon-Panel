import { isMockData } from "@aelytud/kronos-ui";
import { api } from "./client.js";

/** WebSocket URL of a server console (same origin; the session cookie authenticates it). */
export function consoleWsUrl(serverId: string): string {
  if (typeof window === "undefined") return "";
  const url = new URL(
    api.url(`/servers/${encodeURIComponent(serverId)}/console`),
    window.location.href,
  );
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url.toString();
}

/** The console connection: a WebSocket, or a simulated one on mock data (TEMPORARY). */
export interface ConsoleSocket {
  readyState: number;
  onopen: (() => void) | null;
  onclose: (() => void) | null;
  onmessage: ((ev: { data: string }) => void) | null;
  send(data: string): void;
  close(): void;
}

export async function openConsole(serverId: string): Promise<ConsoleSocket> {
  if (isMockData()) {
    const { MockConsole } = await import("../mock/halcyon.js");
    return new MockConsole(serverId);
  }
  return new WebSocket(consoleWsUrl(serverId)) as unknown as ConsoleSocket;
}
export function parseCpuMillicores(qty: string): number {
  const s = qty.trim();
  if (!s) return 0;
  if (s.endsWith("m")) {
    const n = Number.parseFloat(s.slice(0, -1));
    return Number.isFinite(n) ? n : 0;
  }
  const n = Number.parseFloat(s);
  return Number.isFinite(n) ? n * 1000 : 0;
}

export function parseMemoryBytes(qty: string): number {
  const s = qty.trim();
  if (!s) return 0;
  const m = s.match(/^([0-9]+(?:\.[0-9]+)?)\s*([A-Za-z]*)$/);
  if (!m) return 0;
  const n = Number.parseFloat(m[1]!);
  if (!Number.isFinite(n)) return 0;
  const unit = m[2]!;
  const mult: Record<string, number> = {
    "": 1,
    Ki: 1024,
    Mi: 1024 ** 2,
    Gi: 1024 ** 3,
    Ti: 1024 ** 4,
    K: 1000,
    M: 1000 ** 2,
    G: 1000 ** 3,
    T: 1000 ** 4,
  };
  return n * (mult[unit] ?? 1);
}

export function downloadServerFileUrl(serverId: string, relPath: string): string {
  const clean = relPath.replace(/^\/+/, "");
  return api.url(`/servers/${encodeURIComponent(serverId)}/files/download?path=${encodeURIComponent(clean)}`);
}

export async function uploadServerFile(serverId: string, relPath: string, file: File): Promise<void> {
  const clean = relPath.replace(/^\/+/, "");
  if (isMockData()) {
    await api.put(`/servers/${encodeURIComponent(serverId)}/files`, { path: clean, content: await file.text() });
    return;
  }
  const buf = await file.arrayBuffer();
  const res = await fetch(
    api.url(`/servers/${encodeURIComponent(serverId)}/files/upload?path=${encodeURIComponent(clean)}`),
    {
      method: "POST",
      credentials: "include",
      headers: { "Content-Type": "application/octet-stream" },
      body: buf,
    },
  );
  if (!res.ok) {
    const text = await res.text().catch(() => "");
    throw new Error(text || `Upload failed (${res.status})`);
  }
}
