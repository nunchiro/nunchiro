// While a window is connected the core lets a blocking hook wait (bounded) for the user's answer; without
// this heartbeat it answers "no decision" at once and the agent shows its own prompt (spec Decision queue).
import { useEffect } from 'react';
import type { CoreClient } from '../api';

/**
 * The core keeps a 3 s window-presence lease and renews it on the open WebSocket's 2 s idle pass for up to 10 s after
 * each `queue_connect` beat (closing the window ends renewal immediately). Beating every 4 s proves the page script is
 * still alive while cutting idle WebKit/core wakeups 4x.
 */
export const QUEUE_BEAT_MS = 4000;

export function useQueueConnect(core: CoreClient, connected: boolean) {
  useEffect(() => {
    if (!connected) return;
    const beat = () => void core.request({ op: 'queue_connect' }).catch(() => {});
    beat();
    const timer = setInterval(beat, QUEUE_BEAT_MS);
    return () => clearInterval(timer);
  }, [core, connected]);
}
