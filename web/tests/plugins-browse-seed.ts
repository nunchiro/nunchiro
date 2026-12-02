// Settings > Plugins, Browse plugins: the catalogue and install frames answered by the test (plugins-browse.spec.ts,
// and the themes sweep). The catalogue is the repository's own plugins/catalog.json; an install copies the example's
// files into the real core's home, as the core does after its checks, and asks the real core for the list.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, type Core } from './fixtures';
import { openSettings } from './settings-modal';

export const ROOT = path.resolve(import.meta.dirname, '../..');
export const CATALOG = JSON.parse(fs.readFileSync(path.join(ROOT, 'plugins/catalog.json'), 'utf8')).plugins as { id: string; version: string; dir: string; files: { path: string }[] }[];

export async function harness(app: Page, core: Core, version?: string) {
  const ops: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      const action = frame?.request?.op === 'plugin' ? frame.request.action : null;
      if (action?.do === 'catalog') {
        ops.push('catalog');
        const catalog = CATALOG.map((e) => ({ ...e, version: version ?? e.version }));
        return ws.send(JSON.stringify({ id: frame.id, response: { Ok: { type: 'plugin_catalog', catalog } } }));
      }
      if (action?.do === 'install') {
        ops.push(`install ${action.id}`);
        const e = CATALOG.find((x) => x.id === action.id)!;
        const to = path.join(core.home, 'plugins', e.id);
        fs.mkdirSync(to, { recursive: true });
        for (const f of e.files) fs.copyFileSync(path.join(ROOT, e.dir, f.path), path.join(to, f.path));
        return server.send(JSON.stringify({ ...frame, request: { op: 'plugin', action: { do: 'list' } } }));
      }
      server.send(m);
    });
  });
  return ops;
}

/** Opens Settings > Plugins > Browse plugins and returns the catalogue. */
export async function page(app: Page) {
  await openSettings(app);
  await app.locator('.settings > nav button[data-page="plugins"]').click();
  await app.getByRole('button', { name: 'Browse plugins' }).click();
  const browse = app.locator('.plg-browse');
  await expect(browse).toBeVisible();
  return browse;
}
