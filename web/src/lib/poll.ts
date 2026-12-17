import { untrack } from 'svelte';

/** Start immediately, skip busy ticks and catch up when the tab becomes visible. */
export function pollVisible(refresh: () => Promise<void>, interval: number): () => void {
  let busy = false;
  async function tick(): Promise<void> {
    if (document.hidden || busy) return;
    busy = true;
    try {
      await refresh();
    } finally {
      busy = false;
    }
  }

  void untrack(tick);
  const timer = setInterval(tick, interval);
  document.addEventListener('visibilitychange', tick);
  return () => {
    clearInterval(timer);
    document.removeEventListener('visibilitychange', tick);
  };
}
