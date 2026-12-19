// V2.5-33d (ticket 169): a feature registers its Settings page from one file. Pure model checks, no page.
import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { FIELDS, PAGES, parse } from '../src/settings';
import { BUILTIN_PAGES, FEATURE_PAGES, MOVED_PAGES } from '../src/features/builtin';
import { registerSettingsPage } from '../src/features/registry';

// Playwright reuses a worker across spec files and the registry is module state: leave it as found.
const [pages, fields] = [PAGES.length, FIELDS.length];
test.afterEach(() => {
  PAGES.length = pages;
  FIELDS.length = fields;
});

// Needs 149/150 (309459ab): 15 pages became 9; needs 192 (ticket 250): the final draft's 16, machines on its own page again.
test('registry_keeps_builtin_order: the nine built-in pages and their fields survive the move, in nav order', () => {
  // Agents and Accounts became Providers; Orchestration and Advanced moved into Extensions (registered).
  // Ticket 993: Schedules left Settings for its own widget.
  expect(PAGES.slice(0, 11)).toEqual(['general', 'appearance', 'terminal', 'layout', 'alerts', 'keys', 'providers', 'usage', 'git', 'machines', 'libraries']);
  // Since 38: the two Codex reset rows, autoPull, confirmCloseRunning and notifyFocused. Needs 192 (7): the Symbols Nerd Font toggle's field is gone; F5: orchLevel, orchMaxWorkers, orchMaxDepth, orchMerge, orchAutoClose are gone; F7: branchPrefix, worktreeRoot; ticket 608: notifyDefault; ticket 872: scriptWidgets; ticket 1047: barsAutohide; D3: 7 digest.* fields, 4 since the Digest shows every receipt kind; browserAccess left with the Phone and web access page; extWidgets is the Extensions page's Widgets tab; autoEnqueueGuard and staleRetention removed as non-op Git settings
  expect(FIELDS.length).toBe(49); // retired alerts.strip field; the Layout page's widgets field is built in
  expect(FIELDS[0]).toEqual({ page: 'usage', key: 'usage.codex_resets', at: '[data-setting="usage.codex_resets"]' }); // moved to Usage > Limits
});

test('registers_page_and_fields: a registered page joins PAGES after the built-ins, its fields join FIELDS', () => {
  registerSettingsPage({ id: 'unit-page', title: 'Unit page', fields: [{ key: 'unitField', at: '[data-setting="unitField"]' }], render: () => null });
  expect(PAGES.at(-1)).toBe('unit-page');
  expect(FIELDS.at(-1)).toEqual({ page: 'unit-page', key: 'unitField', at: '[data-setting="unitField"]' });
});

test('refuses_clashes: a repeated page id or field key is an error, nothing half-registered', () => {
  expect(() => registerSettingsPage({ id: 'appearance', title: 'Again', render: () => null })).toThrow(/appearance/);
  const before = [PAGES.length, FIELDS.length];
  expect(() => registerSettingsPage({ id: 'clash-page', title: 'Clash', fields: [{ key: 'density', at: 'x' }], render: () => null })).toThrow(/density/);
  expect([PAGES.length, FIELDS.length]).toEqual(before);
});

test('feature_pages_parity: FEATURE_PAGES matches every page registered by features/*.tsx and parses cleanly before SettingsView loads', () => {
  const dir = path.resolve(import.meta.dirname, '../src/features');
  const discovered: string[] = [];
  for (const file of fs.readdirSync(dir).filter((f) => f.endsWith('.tsx')).sort()) {
    const src = fs.readFileSync(path.join(dir, file), 'utf8');
    if (!src.includes('registerSettingsPage(')) continue;
    const direct = /registerSettingsPage\(\s*\{\s*id:\s*'([^']+)'/.exec(src);
    if (direct) {
      discovered.push(direct[1]);
      continue;
    }
    const viaConst = /registerSettingsPage\(\s*\{\s*id:\s*PAGE\b/.test(src) && /(?:export\s+)?const\s+PAGE\s*=\s*'([^']+)'/.exec(src);
    expect(viaConst, `could not extract registerSettingsPage id from ${file}`).toBeTruthy();
    if (viaConst) discovered.push(viaConst[1]);
  }
  expect([...FEATURE_PAGES].sort()).toEqual(discovered.sort());
  expect(new Set(FEATURE_PAGES).size).toBe(FEATURE_PAGES.length);
  for (const id of FEATURE_PAGES) {
    expect(BUILTIN_PAGES, `${id} should not duplicate BUILTIN_PAGES`).not.toContain(id);
    expect(Object.hasOwn(MOVED_PAGES, id), `${id} should not collide with MOVED_PAGES`).toBe(false);
    const { settings, clean } = parse(JSON.stringify({ settingsPage: id }));
    expect(clean, `parse({ settingsPage: "${id}" }) stays clean`).toBe(true);
    expect(settings.settingsPage, `parse preserves "${id}"`).toBe(id);
  }
});
