// A checked switch and the Settings primary button take the active theme's accent, in every place the window draws a switch
// (Settings, the Inspector's schedule switch, the permission sheet, the model popover). The track keeps 3:1 against the
// panel, the knob 3:1 against the track, and the button label 4.5:1 against its fill, in light and dark themes alike.
// No timers: every read follows an expectation that retries until the theme is painted.
import type { Page } from '@playwright/test';
import { THEMES } from '../src/themes/catalog/catalog.gen';
import { STONE_LIGHT_PICK, WARM_CHARCOAL_PICK } from '../src/themes/claude-studio';
import { contrast, deriveTokens } from '../src/themes/derive';
import { parseGhostty } from '../src/themes/ghostty';
import { DARK_PICK, LIGHT_PICK } from '../src/themes/nunchiro';
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { allPageIds, goPage } from './settings-nav';
import { rgb } from './theme-harness';

const PURPLE = parseGhostty(`background = #282a36
foreground = #f8f8f2
selection-background = #44475a
palette = 0=#21222c
palette = 1=#ff5555
palette = 2=#50fa7b
palette = 3=#f1fa8c
palette = 4=#bd93f9
palette = 5=#ff79c6
palette = 6=#8be9fd
palette = 7=#f8f8f2
palette = 8=#6272a4
palette = 9=#ff6e6e
palette = 10=#69ff94
palette = 11=#ffffa5
palette = 12=#d6acff
palette = 13=#ff92df
palette = 14=#a4ffff
palette = 15=#ffffff
`);

// Both defaults, both Nunchiro themes, a catalog light and dark, and an imported theme with its own hue.
const PICKS = [
  STONE_LIGHT_PICK,
  WARM_CHARCOAL_PICK,
  LIGHT_PICK,
  DARK_PICK,
  { id: 'catalog:Catppuccin Latte', name: 'Catppuccin Latte', colors: parseGhostty(THEMES['Catppuccin Latte']) },
  { id: 'catalog:Catppuccin Mocha', name: 'Catppuccin Mocha', colors: parseGhostty(THEMES['Catppuccin Mocha']) },
  { id: 'imported:Dracula', name: 'Dracula', colors: PURPLE, source: 'https://example.invalid/dracula' },
];

const hex = (c: string) => `#${(c.match(/\d+/g) ?? []).slice(0, 3).map((n) => Number(n).toString(16).padStart(2, '0')).join('')}`;

/** What the page paints for the same switch markup at the root, as colours: the track, the knob, and the tokens they read. */
type Look = { track: string; knob: string; accent: string; accentFill: string; onPrimary: string; panel: string; text: string; primary: string };

const tokens = (app: Page) =>
  app.evaluate(() => {
    const probe = document.createElement('i');
    document.body.append(probe);
    const read = (name: string) => {
      probe.style.color = `var(${name}, rgb(1, 2, 3))`;
      return getComputedStyle(probe).color;
    };
    const out = { accent: read('--accent'), accentFill: read('--accent-fill'), onPrimary: read('--on-primary'), panel: read('--panel'), text: read('--text'), primary: read('--primary') };
    probe.remove();
    return out;
  });

/** Markup the window draws only in a flow that is costly to reach (a schedule's row, the permission sheet, the model popover): the
 *  same classes on a bare element, so the rule the real surface uses is the rule measured. */
const BARE = {
  inspector: { html: '<button type="button" class="insp-switch" role="switch" aria-checked="true" aria-label="probe"></button>', track: '::before', knob: '::after', host: '' },
  approval: { html: '<span class="ps-switch"><i class="on"></i></span>', track: '', knob: '::after', host: 'i' },
  popover: { html: '<span class="pk-tg on"></span>', track: '', knob: '::after', host: '' },
} as const;

async function bare(app: Page, kind: keyof typeof BARE): Promise<Pick<Look, 'track' | 'knob'>> {
  return app.evaluate((b) => {
    const wrap = document.createElement('div');
    wrap.innerHTML = b.html;
    document.body.append(wrap);
    const el = (b.host ? wrap.querySelector(b.host) : wrap.firstElementChild) as HTMLElement;
    const out = {
      track: getComputedStyle(el, b.track || null).backgroundColor,
      knob: getComputedStyle(el, b.knob).backgroundColor,
    };
    wrap.remove();
    return out;
  }, BARE[kind]);
}

async function settingsSwitch(app: Page): Promise<Pick<Look, 'track' | 'knob'>> {
  await openSettings(app);
  const on = app.locator('.settings[role="region"] input.stog:checked').first();
  for (const page of await allPageIds(app)) {
    await goPage(app, page);
    if (await on.isVisible()) break;
  }
  await expect(on).toBeVisible();
  return on.evaluate((e) => ({ track: getComputedStyle(e, '::before').backgroundColor, knob: getComputedStyle(e, '::after').backgroundColor }));
}

for (const pick of PICKS) {
  test(`checked_switch_follows_theme_accent: ${pick.name} paints every checked switch in its accent fill, 3:1 track, 3:1 knob, 4.5:1 label`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'one');
    await app.addInitScript((p) => localStorage.getItem('nunchiro.settings.v1') ?? localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: p })), pick);
    await openWindow(app);
    const want = deriveTokens(pick.colors);
    // The page has painted the theme once its accent fill is the derived one (the built-in themes paint the book's own steps).
    const t = await tokens(app);
    expect(t.accentFill, 'the accent fill is a token the theme paints').not.toBe('rgb(1, 2, 3)');
    expect(hex(t.accentFill)).not.toBe(hex(t.text));
    expect(contrast(hex(t.onPrimary), hex(t.accentFill)), 'label on the accent fill').toBeGreaterThanOrEqual(4.5);
    expect(contrast(hex(t.accentFill), hex(t.panel)), 'switch track on the panel').toBeGreaterThanOrEqual(3);
    // A theme that derives its tokens (a catalog or imported one) paints exactly the derived fill.
    if (pick.id !== LIGHT_PICK.id && pick.id !== DARK_PICK.id) expect(t.accentFill).toBe(rgb(want['--accent-fill']));

    const looks: [string, Pick<Look, 'track' | 'knob'>][] = [['Settings', await settingsSwitch(app)]];
    for (const kind of Object.keys(BARE) as (keyof typeof BARE)[]) looks.push([kind, await bare(app, kind)]);
    for (const [where, look] of looks) {
      expect(look.track, `${where}: the checked track is the accent fill, not the ink`).toBe(t.accentFill);
      expect(look.knob, `${where}: the knob is --on-primary`).toBe(t.onPrimary);
      expect(contrast(hex(look.knob), hex(look.track)), `${where}: knob on track`).toBeGreaterThanOrEqual(3);
      expect(contrast(hex(look.track), hex(t.panel)), `${where}: track on the panel`).toBeGreaterThanOrEqual(3);
    }
  });
}

test('checked_switch_changes_with_the_theme: two themes with different hues paint two different Settings switches', async ({ app, core }) => {
  core.shell(core.project('demo'), 'one');
  const pick = (p: unknown) => app.evaluate((v) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: v })), p);
  await app.addInitScript((p) => localStorage.getItem('nunchiro.settings.v1') ?? localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: p })), DARK_PICK);
  await openWindow(app);
  const seen: string[] = [];
  const take = async () => {
    const track = (await settingsSwitch(app)).track;
    expect(track, 'a checked Settings switch is not the monochrome ink').not.toBe((await tokens(app)).text);
    seen.push(track);
  };
  await take();
  await pick({ id: 'imported:Dracula', name: 'Dracula', colors: PURPLE, source: 'https://example.invalid/dracula' });
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await take();
  expect(new Set(seen).size, seen.join(' vs ')).toBe(2);
});

test('settings_primary_is_accent_not_ember: the Settings primary button is the accent fill and its label reads at 4.5:1', async ({ app, core }) => {
  core.shell(core.project('demo'), 'one');
  await app.addInitScript((p) => localStorage.getItem('nunchiro.settings.v1') ?? localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: p })), LIGHT_PICK);
  await openWindow(app);
  await openSettings(app);
  const t = await tokens(app);
  const look = await app.evaluate(() => {
    const host = document.querySelector('.settings[role="region"]')!;
    const b = document.createElement('button');
    b.className = 'btn p';
    b.textContent = 'Go';
    host.append(b);
    const s = getComputedStyle(b);
    const out = { bg: s.backgroundColor, fg: s.color };
    b.remove();
    return out;
  });
  expect(look.bg).toBe(t.accentFill);
  expect(look.fg).toBe(t.onPrimary);
  expect(look.bg, 'not the ember --primary of the main window').not.toBe(t.primary);
  expect(contrast(hex(look.fg), hex(look.bg))).toBeGreaterThanOrEqual(4.5);
});

// The selected Settings page and the selected provider row carry the active theme's accent as a 14% wash, with every word on
// them still at 4.5:1 and the page's icon (the accent) at 3:1; the "New version" badge is the same accent as a tint.
const ACCENT_WASH = 'color-mix(in srgb, var(--accent-fill) 14%, transparent)';
const washLook = (app: Page, sel: string, parts: string[]) =>
  app.locator(sel).first().evaluate(
    (el, { wash, parts }) => {
      const cx = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
      const px = () => `#${[...cx.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('')}`;
      const on = (colours: string[]) => {
        for (const c of colours) ((cx.fillStyle = c), cx.fillRect(0, 0, 1, 1));
        return px();
      };
      // What is under an element, as painted: its own and its ancestors' backgrounds, the furthest first.
      const ground = (e: Element | null): string[] => (e ? [...ground(e.parentElement), getComputedStyle(e).backgroundColor] : ['#fff']);
      const probe = document.createElement('i');
      probe.style.background = wash;
      probe.style.color = 'var(--accent-fill)';
      el.append(probe);
      const s = getComputedStyle(probe);
      const want = { wash: s.backgroundColor, accent: s.color };
      probe.remove();
      return {
        bg: getComputedStyle(el).backgroundColor,
        ...want,
        parts: parts.map((p) => {
          const e = p ? el.querySelector(p)! : el;
          const g = ground(e);
          return { part: p, raw: getComputedStyle(e).color, ground: on(g), fg: on([...g, getComputedStyle(e).color]) };
        }),
      };
    },
    { wash: ACCENT_WASH, parts },
  );

for (const pick of PICKS) {
  test(`settings_selection_takes_theme_accent: ${pick.name} washes the selected page, provider row and update badge, 4.5:1 words`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'one');
    await app.addInitScript((p) => localStorage.getItem('nunchiro.settings.v1') ?? localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: p })), pick);
    await openWindow(app);
    await openSettings(app);
    await goPage(app, 'providers');
    const row = '#s-accounts .psplit-opt[aria-selected="true"]';
    await expect(app.locator(row)).toBeVisible();
    await app.mouse.move(2, 2); // no hover tint on what is measured

    const nav = await washLook(app, '.settings[role="region"] > nav button[aria-current="page"]', ['.lab', '.nico']);
    expect(nav.bg, 'the selected page').toBe(nav.wash);
    expect(contrast(nav.parts[0].fg, nav.parts[0].ground), 'page name').toBeGreaterThanOrEqual(4.5);
    expect(nav.parts[1].raw, 'page icon').toBe(nav.accent);
    expect(contrast(nav.parts[1].fg, nav.parts[1].ground), 'page icon').toBeGreaterThanOrEqual(3);

    // The badge shows only with a newer version out, so the same markup is put in the selected row and in one beside it.
    await app.evaluate(() => {
      for (const top of document.querySelectorAll('#s-accounts .psplit-opt .psplit-row-top')) {
        const b = document.createElement('span');
        b.className = 'psplit-upd-badge';
        b.textContent = 'New version';
        top.append(b);
      }
    });
    const on = await washLook(app, row, ['.psplit-row-name', '.psplit-row-sub', '.psplit-upd-badge']);
    expect(on.bg, 'the selected provider row').toBe(on.wash);
    for (const p of on.parts) expect(contrast(p.fg, p.ground), p.part).toBeGreaterThanOrEqual(4.5);
    for (const sel of [row, '#s-accounts .psplit-opt[aria-selected="false"]']) {
      const badge = await washLook(app, `${sel} .psplit-upd-badge`, ['']);
      expect(badge.bg, `${sel}: badge`).toBe(badge.wash);
      expect(contrast(badge.parts[0].fg, badge.parts[0].ground), `${sel}: badge`).toBeGreaterThanOrEqual(4.5);
    }
  });
}
