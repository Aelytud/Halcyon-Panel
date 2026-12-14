import { api } from "./client.js";
export { parseCpuMillicores, parseMemoryBytes } from "../types/halcyon.js";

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

export function openConsole(serverId: string): WebSocket {
  return new WebSocket(consoleWsUrl(serverId));
}

export function downloadServerFileUrl(serverId: string, relPath: string): string {
  const clean = relPath.replace(/^\/+/, "");
  return api.url(`/servers/${encodeURIComponent(serverId)}/files/download?path=${encodeURIComponent(clean)}`);
}

export async function uploadServerFile(serverId: string, relPath: string, file: File): Promise<void> {
  const clean = relPath.replace(/^\/+/, "");
  await api.post(
    `/servers/${encodeURIComponent(serverId)}/files/upload`,
    file,
    {
      query: { path: clean },
      headers: { "Content-Type": "application/octet-stream" },
    },
  );
}
