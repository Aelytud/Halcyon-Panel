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
