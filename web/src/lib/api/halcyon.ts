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
