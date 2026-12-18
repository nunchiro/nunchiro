// Web-only Hands permissions & pane seams:
// 1. Main-app TCC warning row mounted & localized in Settings > macOS permissions
// 2. Hands pane error formatting via ErrorLine + offline Settings > macOS permissions link
// 3. Entry: Open Hands jump from Settings > Permissions & Approvals > Mac apps -> closes Settings & opens [data-hands-pane]
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { mates, tokenClaude } from './leader-990';
import { macApps, macAppsCore, ROSTER } from './mac-apps-seed';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type Frame = { id: number; request?: { op: string; [k: string]: unknown } };

function handsZoneLayout(): string {
  return [
    'version = 1',
    'locked = false',
    '',
    '[root]',
    'id = "main"',
    'split = "row"',
    '',
    '[[root.children]]',
    'id = "term"',
    'widgets = ["terminal", "composer"]',
    '',
    '[[root.children]]',
    'id = "hands-slot"',
    'widgets = ["hands"]',
    '',
  ].join('\n');
}

async function fakeTauriApp(app: Page) {
  await app.addInitScript(() => {
    const w = window as unknown as { __opened: unknown[]; __TAURI_INTERNALS__: unknown };
    w.__opened = [];
    w.__TAURI_INTERNALS__ = {
      invoke: (cmd: string, args?: { url?: string }) => {
        if (cmd === 'plugin:opener|open_url') w.__opened.push(args?.url);
        return Promise.resolve(cmd === 'permission_status' ? { full_disk: true, volumes: 'granted' } : null);
      },
      transformCallback: () => 0,
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    };
  });
}

async function routeHands(app: Page, reply: (r: NonNullable<Frame['request']>) => object | undefined) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      const response = f?.request && reply(f.request);
      if (!response) return server.send(m);
      ws.send(JSON.stringify({ id: f.id, response }));
    });
    server.onMessage((m) => ws.send(m));
  });
}

test('macos_permissions_renders_localized_tcc_warning_row_and_hides_when_clear', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fakeTauriApp(app);

  let tccReply = {
    type: 'hands_tcc_check',
    warning: true,
    held: ['accessibility', 'automation_notes'],
    grants: {},
  };

  await routeHands(app, (r) => {
    if (r.op === 'hands_status') return { Ok: { type: 'hands_status', available: true, granted_apps: ['accessibility'] } };
    if (r.op === 'hands_tcc_check') return { Ok: tccReply };
    return undefined;
  });

  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'permissions');

  const warn = app.locator('[data-testid="hands-tcc-warning-row"]');
  await expect(warn).toBeVisible();
  await expect(warn).toHaveAttribute('role', 'alert');
  await expect(warn).toContainText('Main app holds macOS permissions (Accessibility, Automation (Notes))');
  await expect(warn).toContainText('only Nunchiro Hands.app holds them');

  await warn.getByRole('button', { name: 'Open Privacy Settings' }).click();
  await expect
    .poll(() => app.evaluate(() => (window as unknown as { __opened: unknown[] }).__opened))
    .toEqual(['x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility']);

  tccReply = { type: 'hands_tcc_check', warning: false, held: [], grants: {} };
  await expect(warn).toHaveCount(0, { timeout: 6000 });
});

test('hands_pane_formats_errors_with_error_line_and_links_to_permissions_when_offline', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());
  await fakeTauriApp(app);

  let failState = true;
  await routeHands(app, (r) => {
    if (r.op === 'hands_pane_state') {
      if (failState) {
        return { Err: 'hands_app_denied: hands kill-switch is not ready; leases and mutating verbs are refused fail-closed' };
      }
      return {
        Ok: {
          type: 'hands_pane_state',
          available: false,
          kill_switch_ready: false,
          hotkey: '⌃⌥⌘.',
          leases: [],
          ax_outline: null,
          latest_witness: null,
          log: [],
        },
      };
    }
    if (r.op === 'hands_status') return { Ok: { type: 'hands_status', available: false, granted_apps: [] } };
    if (r.op === 'hands_tcc_check') return { Ok: { type: 'hands_tcc_check', warning: false, held: [], grants: {} } };
    return undefined;
  });

  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');
  await expect(pane).toBeVisible();

  // ErrorLine formats the core refusal into plain translated copy with raw details collapsed.
  const alert = pane.locator('[data-error="plain"][role="alert"]');
  await expect(alert).toBeVisible();
  await expect(alert.locator('details.err-details')).not.toHaveAttribute('open', '');
  const visibleWithoutDetails = await alert.evaluate((el) => {
    const clone = el.cloneNode(true) as HTMLElement;
    clone.querySelectorAll('details').forEach((d) => d.remove());
    return clone.textContent ?? '';
  });
  expect(visibleWithoutDetails).not.toContain('hands_app_denied:');

  // Switch to offline state (helper unavailable, kill-switch off) and click the permissions link.
  failState = false;
  const permsBtn = pane.locator('[data-act="open-permissions"]');
  await expect(permsBtn).toBeVisible({ timeout: 6000 });
  await expect(permsBtn).toHaveText('Settings > macOS permissions');
  await permsBtn.click();

  await expect(app.locator('.settings .phd h1')).toHaveText('macOS permissions');
  await expect(app.locator('[data-row="perm.accessibility"]')).toBeVisible();
  await expect(app.locator('[data-row="perm.accessibility"] button')).toBeFocused();
});

test('hands_pane_hides_permissions_link_in_plain_browser_without_tauri', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());

  await routeHands(app, (r) => {
    if (r.op === 'hands_pane_state') {
      return {
        Ok: {
          type: 'hands_pane_state',
          available: false,
          kill_switch_ready: false,
          hotkey: '⌃⌥⌘.',
          leases: [],
          ax_outline: null,
          latest_witness: null,
          log: [],
        },
      };
    }
    return undefined;
  });

  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');
  await expect(pane).toBeVisible();
  await expect(pane.locator('[data-kill-switch-ready="false"]')).toBeVisible();
  await expect(pane.locator('[data-act="open-permissions"]')).toHaveCount(0);
});

test('entry_mac_apps_open_hands_closes_settings_and_opens_hands_pane', async ({ app, core }) => {
  tokenClaude(core);
  mates(core, ROSTER);
  await macAppsCore(app, macApps(), {
    reply: (r) =>
      r.op === 'hands_pane_state'
        ? {
            Ok: {
              type: 'hands_pane_state',
              available: true,
              kill_switch_ready: true,
              hotkey: '⌃⌥⌘.',
              leases: [],
              ax_outline: null,
              latest_witness: null,
              log: [],
            },
          }
        : undefined,
  });

  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  const section = app.getByRole('region', { name: 'Mac apps' });
  await expect(section.locator('.ma-list')).toBeVisible();

  await section.getByRole('button', { name: 'Open Hands' }).click();

  await expect(app.locator('.settings')).toHaveCount(0);
  await expect(app.locator('[data-hands-pane]')).toBeVisible();
});
