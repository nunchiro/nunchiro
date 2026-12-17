// T-4 (FINAL-SPEC §4.9, §7.5): Settings quiet-chrome colour guard.
// No Settings page may paint root ember (--primary / --you / --light-you / --you-text) or working blue (--run),
// nor running blue (--light-run) outside an active [data-running] indicator. Theme preview cards are exempt as content.
// Keyboard focus rings and search [data-found] highlights inside Settings must resolve to neutral ink (--control-bg).
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { allPageIds, goPage } from './settings-nav';

test('settings_brand_colours: zero banned warm or working-blue chrome, neutral ink focus and search highlight', async ({ app, core }) => {
  core.shell(core.project('demo'), 'one');
  await openWindow(app);
  await openSettings(app);

  const pages = await allPageIds(app);
  expect(pages.length).toBeGreaterThan(0);

  const violations: string[] = [];
  for (const id of pages) {
    await goPage(app, id);
    await app.waitForTimeout(80);
    const hits = await app.evaluate(() => {
      const probe = (v: string) => {
        const e = document.createElement('i');
        e.style.color = `var(${v})`;
        document.body.append(e);
        const c = getComputedStyle(e).color;
        e.remove();
        return c;
      };
      const no = new Set(['--you', '--light-you', '--you-text', '--run', '--primary'].map(probe));
      const running = probe('--light-run');
      const out: string[] = [];
      // Theme preview cards and explicit chat-accent colour swatches show theme/accent samples as content.
      // Keyboard > Hints draws blue for a hint letter and orange for a kind key (dots, preview labels and kind caps): the colours
      // are the content there, the same sample role as a theme card.
      const exempt = (el: HTMLElement) =>
        !!el.closest('.theme-card, .tcard, .theme-swatches, [data-theme-preview], [data-swatch]') || (!!el.closest('.hints-set') && el.matches('.dot, .lt, .kd, .kr .cap-k'));
      for (const el of document.querySelectorAll<HTMLElement>(".settings[role='region'] *")) {
        if (exempt(el)) continue;
        const r = el.getBoundingClientRect();
        if (!r.width && !r.height) continue;
        const s = getComputedStyle(el);
        if (s.visibility === 'hidden' || s.opacity === '0') continue;
        const props = ['color', 'backgroundColor', 'borderTopColor', 'borderLeftColor', 'outlineColor', 'fill', 'stroke'] as const;
        for (const p of props) {
          if (p === 'outlineColor' && s.outlineStyle === 'none') continue;
          if (p === 'borderTopColor' && s.borderTopStyle === 'none') continue;
          if (p === 'borderLeftColor' && s.borderLeftStyle === 'none') continue;
          const c = s[p];
          if (no.has(c)) out.push(`${el.tagName.toLowerCase()}.${el.className} ${p}=${c}`);
          if (c === running && !el.closest('[data-running]')) {
            out.push(`${el.tagName.toLowerCase()}.${el.className} ${p}=running-blue outside [data-running]`);
          }
        }
      }
      return out;
    });
    for (const h of hits) violations.push(`${id}: ${h}`);
  }
  expect(violations).toEqual([]);

  // Tab through Settings controls: every visible focus ring must be neutral ink (--control-bg).
  await goPage(app, 'general');
  const controlBg = await app.evaluate(() => {
    const e = document.createElement('i');
    e.style.color = 'var(--control-bg)';
    document.body.append(e);
    const c = getComputedStyle(e).color;
    e.remove();
    return c;
  });

  const search = app.locator(".settings[role='region'] > nav input.search").first();
  await search.focus();
  let checked = 0;
  for (let i = 0; i < 12; i++) {
    await app.keyboard.press('Tab');
    const ring = await app.evaluate(() => {
      const a = document.activeElement as HTMLElement | null;
      if (!a || !a.closest(".settings[role='region']")) return null;
      const s = getComputedStyle(a);
      if (s.outlineStyle === 'none' || parseFloat(s.outlineWidth) === 0) return null;
      return { tag: a.tagName, cls: a.className, color: s.outlineColor };
    });
    if (ring) {
      expect(ring.color, `${ring.tag}.${ring.cls}`).toBe(controlBg);
      checked++;
    }
  }
  expect(checked).toBeGreaterThan(0);

  // Search highlight ([data-found]) outline is neutral ink.
  await search.fill('Language');
  const hit = app.locator(".settings[role='region'] > nav .smatches button").first();
  await expect(hit).toBeVisible();
  await hit.click();
  const found = app.locator(".settings[role='region'] [data-found]").first();
  await expect(found).toBeVisible();
  await expect(found).toHaveCSS('outline-color', controlBg);
});
