// Settings frame (FINAL-SPEC §4.1-4.8): 22 px page title with one summary line of the page's values,
// bare 16 px stroke icons in the rail (no coloured tiles, no orange/red/blue), and the chosen segment raised on the panel.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { allPageIds, goPage } from './settings-nav';

const nav = (app: Page) => app.getByRole('navigation', { name: 'Settings pages' });
const go = goPage;

test('frame_1043: summary line under the title, updates live on value change', async ({ app }) => {
  await openWindow(app);
  await openSettings(app);
  await go(app, 'appearance');
  const sum = app.locator('.settings .phd .ssum');
  await expect(sum).toHaveText(/^Theme Nunchiro (Light|Dark) \(follows the system\) · Rows 32 px · Chat text 14\.5 px$/);
  expect(await app.locator('.settings .phd h1').evaluate((e) => getComputedStyle(e).fontSize)).toBe('22px');
  // A value change shows at once.
  await app.locator('[data-row="type.chatSize"] input').fill('16');
  await app.locator('[data-row="type.chatSize"] input').blur();
  await expect(sum).toContainText('Chat text 16 px');
});

test('frame_1043: every Settings page shows a summary line under its title', async ({ app }) => {
  test.setTimeout(90_000);
  await openWindow(app);
  await openSettings(app);
  const ids = await allPageIds(app);
  expect(ids.length).toBeGreaterThanOrEqual(21);
  const sum = app.locator('.settings .phd .ssum');
  for (const id of ids) {
    await go(app, id);
    await expect(app.locator(`#snav-${id}`)).toHaveAttribute('aria-current', 'page');
    await expect(sum, id).toHaveText(/\S/, { timeout: 15_000 });
    await expect(sum.locator('b').first(), id).toBeVisible();
  }
});

test('frame_1043: rail icons are bare monochrome strokes (no coloured tiles); chosen segment is raised', async ({ app }) => {
  await openWindow(app);
  await openSettings(app);
  const icons = await nav(app).locator('button[data-page] .nico').evaluateAll((all) =>
    all.map((e) => ({ bg: getComputedStyle(e).backgroundColor, fg: getComputedStyle(e).color })),
  );
  expect(icons.length).toBeGreaterThanOrEqual(21);
  const banned = await app.evaluate(() =>
    ['--you', '--bad', '--run'].map((v) => {
      const d = document.createElement('i');
      d.style.color = `var(${v})`;
      document.body.append(d);
      const c = getComputedStyle(d).color;
      d.remove();
      return c;
    }),
  );
  for (const ic of icons) {
    expect(ic.bg).toBe('rgba(0, 0, 0, 0)');
    expect(banned).not.toContain(ic.fg);
  }
  await go(app, 'appearance');
  const on = app.locator('.settings .sseg label:has(input:checked)').first();
  const s = await on.evaluate((e) => ({ bg: getComputedStyle(e).backgroundColor, sh: getComputedStyle(e).boxShadow }));
  const raised = await app.evaluate(() => {
    const d = document.createElement('i');
    d.style.color = 'var(--raised)';
    document.body.append(d);
    const c = getComputedStyle(d).color;
    d.remove();
    return c;
  });
  expect(s.bg).toBe(raised);
  expect(s.sh).not.toBe('none');
});

// Review w111 M2: a page that reads its values first keeps the summary line's place, so its body does not move down when
// the values arrive. Samples the body's top on every frame from the click until the line is filled.
test("frame_1043: the body does not move when a page's summary arrives", async ({ app }) => {
  test.setTimeout(90_000);
  await openWindow(app);
  await openSettings(app);
  const sum = app.locator('.settings .phd .ssum');
  await go(app, 'general');
  for (const id of ['team', 'notes', 'extensions', 'git', 'machines', 'browser', 'libraries', 'history', 'providers']) {
    await go(app, 'general');
    await expect(sum).toHaveText(/\S/);
    await app.evaluate(() => {
      const w = window as unknown as { __tops: [string, number][]; __stop: boolean };
      w.__tops = [];
      w.__stop = false;
      const tick = () => {
        const b = document.querySelector('.settings .spage > .sbody');
        if (b) w.__tops.push([document.querySelector('.settings .phd h1')?.textContent ?? '', Math.round(b.getBoundingClientRect().top)]);
        if (!w.__stop) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    await go(app, id);
    await expect(sum, id).toHaveText(/\S/, { timeout: 15_000 });
    await app.waitForTimeout(100);
    const title = await app.locator('.settings .phd h1').textContent();
    const all = await app.evaluate(() => (((window as unknown as { __stop: boolean }).__stop = true), (window as unknown as { __tops: [string, number][] }).__tops));
    const tops = all.filter(([h]) => h === title).map(([, top]) => top);
    expect(tops.length, id).toBeGreaterThan(0);
    expect(new Set(tops), `${id}: ${tops.join(',')}`).toEqual(new Set([tops[0]]));
  }
});

// Review w111 M1: Skills & hooks counts every switch it shows, and follows one switched off.
test("frame_1043: Skills & hooks summary counts the page's switches", async ({ app }) => {
  await openWindow(app);
  await openSettings(app);
  await go(app, 'extensions');
  const sum = app.locator('.settings .phd .ssum');
  const count = () => app.locator('.settings .sbody input[role="switch"]').evaluateAll((all) => [all.filter((e) => (e as HTMLInputElement).checked).length, all.length]);
  await expect(sum).toContainText('Turned on');
  const [on, all] = await count();
  expect(all).toBeGreaterThanOrEqual(3);
  await expect(sum).toContainText(`Turned on ${on} of ${all}`);
  await app.locator('[data-setting="orchEnabled"]').click();
  await expect(sum).toContainText(`Turned on ${on - 1} of ${all}`);
});
