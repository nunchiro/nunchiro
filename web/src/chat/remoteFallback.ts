// REMOTE-CHAT-01: tracks remote sessions whose host runs an older protocol without structured chat,
// so the tab falls back cleanly to raw PTY with a calm notice and stops retrying ChatFrame.
import { useSyncExternalStore } from 'react';

const listeners = new Set<() => void>();
let fallbackIds: ReadonlySet<string> = new Set();

const subscribe = (fn: () => void) => {
  listeners.add(fn);
  return () => void listeners.delete(fn);
};

const snapshot = () => fallbackIds;

export function markOlderRemoteChat(id: string) {
  if (fallbackIds.has(id)) return;
  const next = new Set(fallbackIds);
  next.add(id);
  fallbackIds = next;
  listeners.forEach((fn) => fn());
}

export function isOlderRemoteChat(id: string | undefined): boolean {
  return !!id && fallbackIds.has(id);
}

export function useOlderRemoteChats(): ReadonlySet<string> {
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}

export function useOlderRemoteChat(id: string | undefined): boolean {
  const set = useOlderRemoteChats();
  return !!id && set.has(id);
}
