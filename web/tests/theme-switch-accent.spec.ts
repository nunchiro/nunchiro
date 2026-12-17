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
    if (pick.id.startsWith('imported:') || pick.id.startsWith('catalog:Catppuccin')) expect(t.accentFill).toBe(rgb(want['--accent-fill']));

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
