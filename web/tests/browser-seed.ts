// The app's bridge for the browser view, answered with nothing and each call kept in `window.__calls`
// (browser-centre-tab.spec.ts, and the themes sweep).
import type { Page } from '@playwright/test';

export type Call = [string, Record<string, unknown>];
export const fakeApp = (page: Page) =>
  page.addInitScript(() => {
    const w = window as unknown as { __calls: Call[]; __TAURI_INTERNALS__: unknown };
    w.__calls = [];
    w.__TAURI_INTERNALS__ = { invoke: (cmd: string, args: Record<string, unknown>) => (w.__calls.push([cmd, args]), Promise.resolve(null)), transformCallback: () => 1, metadata: {} };
  });
