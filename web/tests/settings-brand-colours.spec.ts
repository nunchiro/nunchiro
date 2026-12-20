// T-4 (FINAL-SPEC §4.9, §7.5): Settings colour guard.
// No Settings page may paint root ember (--primary / --you / --light-you / --you-text) or working blue (--run). Theme preview
// cards are exempt as content. Settings controls take the theme accent (--accent), so the working-dot colour (--light-run, the
// same value in a derived theme) is no longer banned there. Keyboard focus rings and search [data-found] highlights inside
// Settings must resolve to the accent.
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { allPageIds, goPage } from './settings-nav';

test('settings_brand_colours: zero banned ember or working-blue words, accent focus and search highlight', async ({ app, core }) => {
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
      // --run is the accent in some schemes (dark), so it is banned only where it differs from the accent fill.
      const fill = probe('--accent-fill');
      const banned = ['--you', '--light-you', '--you-text', '--primary'];
      if (probe('--run') !== fill) banned.push('--run');
      const no = new Set(banned.map(probe));
      const out: string[] = [];
      // Theme preview cards and explicit chat-accent colour swatches show theme/accent samples as content.
      // A provider's own mark keeps its brand colour here as in the tree and the tabs: the mark is the content.
      // Keyboard > Hints draws blue for a hint letter and orange for a kind key (dots, preview labels and kind caps): the colours
      // are the content there, the same sample role as a theme card.
      const exempt = (el: HTMLElement) =>
        !!el.closest('.prv-mark .agent-logo.claude') || !!el.closest('.theme-card, .tcard, .theme-swatches, [data-theme-preview], [data-swatch]') || (!!el.closest('.hints-set') && el.matches('.dot, .lt, .kd, .kr .cap-k'));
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
        }
      }
      return out;
    });
    for (const h of hits) violations.push(`${id}: ${h}`);
  }
  expect(violations).toEqual([]);

  // Tab through Settings controls: every visible focus ring must be the accent.
  await goPage(app, 'general');
  const accent = await app.evaluate(() => {
    const e = document.createElement('i');
    e.style.color = 'var(--accent)';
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
      expect(ring.color, `${ring.tag}.${ring.cls}`).toBe(accent);
      checked++;
    }
  }
  expect(checked).toBeGreaterThan(0);

  // Search highlight ([data-found]) outline is the accent.
  await search.fill('Language');
  const hit = app.locator(".settings[role='region'] > nav .smatches button").first();
  await expect(hit).toBeVisible();
  await hit.click();
  const found = app.locator(".settings[role='region'] [data-found]").first();
  await expect(found).toBeVisible();
  await expect(found).toHaveCSS('outline-color', accent);
});
