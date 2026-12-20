import { useSyncExternalStore } from 'react';

const listeners = new Set<() => void>();
let recent: string | undefined;
let timer: number;
export function installedBot(id?: string) {
  window.clearTimeout(timer);
  recent = id;
  if (id) timer = window.setTimeout(() => installedBot(), 10000);
  listeners.forEach((notify) => notify());
}
export function useInstalled(id: string) {
  const active = useSyncExternalStore(
    (notify) => (listeners.add(notify), () => void listeners.delete(notify)),
    () => recent === id,
  );
  return [active, () => installedBot()] as const;
}
