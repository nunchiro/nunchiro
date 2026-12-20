// Provider brand logos in Settings > Providers and the "+" new-session popover:
// Claude, Codex, and Antigravity render crisp vector <AgentLogo> SVGs while other ACP/catalogue entries keep monograms.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

async function openProviders(app: Page) {
  await openSettings(app);
  await goPage(app, 'providers');
  await expect(app.locator('#s-accounts')).toBeVisible();
}

function setupAgents(core: Core, entries: string[]) {
  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nif [ "$1" = "--version" ]; then echo "' + name + ' 2.1.4"; exit 0; fi\nexit 1\n', { mode: 0o700 });
  }
  const toml = entries.map((name) => tomlEntry(name, fakeAcp(core, name === 'antigravity' ? 'agy' : name, `${name} 1.0.0`))).join('\n');
  fs.writeFileSync(agentsToml(core), toml);
  for (const name of entries) {
    ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });
  }
}

test('providers_brand_logos_in_list_detail_and_catalogue', async ({ app, core }) => {
  setupAgents(core, ['acme']);
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app);
  await openProviders(app);

  const listbox = app.locator('#s-accounts [role="listbox"]');
  await expect(listbox.locator('[role="option"]')).toHaveCount(5, { timeout: 15_000 });
  const detail = app.locator('#s-accounts .psplit-detail');

  // Left provider list: Claude, Codex, and Antigravity render crisp SVG marks instead of C / X / Ag text circles.
  const branded: [string, string][] = [
    ['claude', 'svg.agent-logo.claude'],
    ['codex', 'svg.agent-logo'],
    ['antigravity', 'svg.agent-logo.antigravity'],
  ];

  for (const [id, selector] of branded) {
    const optMark = listbox.locator(`[role="option"][data-agent="${id}"] .prv-mark`);
    await expect(optMark).toHaveText('');
    const listSvg = optMark.locator(selector);
    await expect(listSvg).toHaveCount(1);
    await expect(listSvg).toHaveAttribute('aria-hidden', 'true');
    await expect(listSvg).toHaveAttribute('viewBox', '0 0 24 24');
    await expect(listSvg).toHaveAttribute('fill', 'currentColor');
    const listBox = await listSvg.boundingBox();
    expect(listBox?.width).toBe(14);
    expect(listBox?.height).toBe(14);

    // Detail header renders the matching larger SVG mark.
    await listbox.locator(`[role="option"][data-agent="${id}"]`).click();
    const headMark = detail.locator(`[data-agent-detail="${id}"] .psplit-dhead .prv-mark.lg`);
    await expect(headMark).toHaveText('');
    const headSvg = headMark.locator(selector);
    await expect(headSvg).toHaveCount(1);
    const headBox = await headSvg.boundingBox();
    expect(headBox?.width).toBe(16);
    expect(headBox?.height).toBe(16);
  }

  // Other ACP agents keep their letter monogram in both list and detail header.
  const acmeMark = listbox.locator('[role="option"][data-agent="acme"] .prv-mark');
  await expect(acmeMark).toHaveText('A');
  await expect(acmeMark.locator('svg.agent-logo')).toHaveCount(0);
  await listbox.locator('[role="option"][data-agent="acme"]').click();
  const acmeHead = detail.locator('[data-agent-detail="acme"] .psplit-dhead .prv-mark.lg');
  await expect(acmeHead).toHaveText('A');
  await expect(acmeHead.locator('svg.agent-logo')).toHaveCount(0);

  // "+ Add agent" catalogue keeps monograms for other providers (OpenCode, Cursor, Hermes).
  await listbox.locator('[role="option"][data-agent="__add__"]').click();
  await expect(detail.locator('[data-agent-detail="__add__"]')).toBeVisible();
  for (const [id, mono] of [['opencode', 'O'], ['cursor', 'Cu'], ['hermes', 'He']] as const) {
    const mark = detail.locator(`[data-tile="${id}"] .prv-mark`);
    await expect(mark).toHaveText(mono);
    await expect(mark.locator('svg.agent-logo')).toHaveCount(0);
  }

  // Light and Dark themes both apply crisp currentColor contrast to the provider SVGs.
  const readColors = () =>
    app.evaluate(() => {
      const pick = (sel: string) => getComputedStyle(document.querySelector(sel)!).color;
      return {
        claude: pick('#s-accounts [role="option"][data-agent="claude"] svg.agent-logo.claude'),
        codex: pick('#s-accounts [role="option"][data-agent="codex"] svg.agent-logo'),
        antigravity: pick('#s-accounts [role="option"][data-agent="antigravity"] svg.agent-logo.antigravity'),
      };
    });
  await app.emulateMedia({ colorScheme: 'light' });
  await expect(app.locator('html')).toHaveAttribute('data-theme', 'light');
  const light = await readColors();
  await app.emulateMedia({ colorScheme: 'dark' });
  await expect(app.locator('html')).toHaveAttribute('data-theme', 'dark');
  const dark = await readColors();
  expect(light.claude).not.toBe(dark.claude);
  expect(light.codex).not.toBe(dark.codex);
  expect(light.antigravity).not.toBe(dark.antigravity);
  expect(light.antigravity).toBe(light.codex);
  expect(dark.antigravity).toBe(dark.codex);
});

test('plus_popover_renders_antigravity_vector_mark', async ({ app, core }) => {
  setupAgents(core, ['antigravity', 'acme']);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);

  await app.getByRole('button', { name: 'New session', exact: true }).click();
  const pop = app.getByRole('dialog', { name: 'New tab' });
  await expect(pop).toBeVisible();

  await expect(pop.getByRole('option', { name: 'Claude' }).locator('svg.agent-logo.claude')).toHaveCount(1);
  await expect(pop.getByRole('option', { name: 'Codex' }).locator('svg.agent-logo')).toHaveCount(1);

  const agRow = pop.getByRole('option', { name: /Antigravity/ });
  await expect(agRow).toHaveCount(1);
  const agSvg = agRow.locator('svg.agent-logo.antigravity');
  await expect(agSvg).toHaveCount(1);
  await expect(agSvg).toHaveAttribute('aria-hidden', 'true');
  await expect(agSvg).toHaveAttribute('viewBox', '0 0 24 24');
  await expect(agSvg).toHaveAttribute('fill', 'currentColor');
  await expect(agRow.locator('.agent-logo.letter')).toHaveCount(0);

  const acmeRow = pop.getByRole('option', { name: /acme/ });
  await expect(acmeRow).toHaveCount(1);
  await expect(acmeRow.locator('span.agent-logo.letter')).toHaveText('A');
  await expect(acmeRow.locator('svg.agent-logo')).toHaveCount(0);
});

test('Settings keeps Claude logo colour', async ({ app, core }) => {
  setupAgents(core, ['acme']);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openProviders(app);
  const logo = app.locator('#s-accounts [role="option"][data-agent="claude"] svg.agent-logo.claude');
  await expect(logo).toBeVisible();
  for (const colorScheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme });
    await expect(app.locator('html')).toHaveAttribute('data-theme', colorScheme);
    const want = await app.evaluate(() => {
      const e = document.createElement('i');
      e.style.color = 'var(--you)';
      document.body.append(e);
      const c = getComputedStyle(e).color;
      e.remove();
      return c;
    });
    await expect(logo, colorScheme).toHaveCSS('color', want);
  }
});
