// Settings > Keyboard > Hints, redesigned: the colour language (blue hint letter, orange kind key) in both schemes, the
// two-group Kind keys list, the live preview, the area filter on the drawing, the alphabet field, and narrow widths.
import { contrast } from '../src/themes/derive';
import { expect, openWindow, stripOnTop, test, type Core } from './fixtures';
import type { Page } from '@playwright/test';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

const hex = (rgb: string) => `#${rgb.match(/\d+/g)!.slice(0, 3).map((v) => Number(v).toString(16).padStart(2, '0')).join('')}`;
const channels = (rgb: string) => rgb.match(/\d+/g)!.slice(0, 3).map(Number);
const blue = (rgb: string) => {
  const [r, , b] = channels(rgb);
  return b > r + 30;
};
const orange = (rgb: string) => {
  const [r, , b] = channels(rgb);
  return r > b + 40;
};

async function openHints(app: Page, core: Core, scheme?: 'dark' | 'light') {
  core.shell(core.project('demo'), 'alpha');
  if (scheme) await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
  await openWindow(app);
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'Keyboard');
  await app.getByRole('button', { name: 'Options ↓' }).click();
  return app.getByRole('region', { name: 'Hints' });
}

for (const scheme of ['dark', 'light'] as const) {
  // The owner's screenshot: the drawing's dots were ink in both schemes while its legend said blue and orange.
  test(`hints_kbd_dot_colours_${scheme}: a hint-letter dot is blue and a kind-key dot is orange, each readable on its key`, async ({ app, core }) => {
    await openHints(app, core, scheme);
    const m = await app.evaluate(() => {
      const css = (sel: string, prop: 'color' | 'backgroundColor') => getComputedStyle(document.querySelector(sel)!)[prop];
      return {
        // A key in the alphabet (a), a Shift filter's key (t) and a label-prefix key (p).
        letterDot: css('[data-code="KeyA"] .dot[data-type="index"]', 'backgroundColor'),
        filterDot: css('[data-code="KeyT"] .dot[data-type="filter"]', 'backgroundColor'),
        prefixDot: css('[data-code="KeyP"] .dot[data-type="kind"]', 'backgroundColor'),
        keyBg: css('[data-code="KeyA"]', 'backgroundColor'),
      };
    });
    expect(blue(m.letterDot), `letter dot ${m.letterDot} is blue`).toBe(true);
    expect(orange(m.filterDot), `Shift filter dot ${m.filterDot} is orange`).toBe(true);
    expect(orange(m.prefixDot), `prefix dot ${m.prefixDot} is orange`).toBe(true);
    // Marks keep 3:1 on the key they sit on.
    for (const dot of [m.letterDot, m.filterDot, m.prefixDot]) expect(contrast(hex(dot), hex(m.keyBg))).toBeGreaterThanOrEqual(3);
  });

  test(`hints_kbd_label_colours_${scheme}: preview letters and kind caps are blue and orange words, no yellow chip, 4.5:1`, async ({ app, core }) => {
    await openHints(app, core, scheme);
    const m = await app.evaluate(() => {
      const css = (sel: string, prop: 'color' | 'backgroundColor') => getComputedStyle(document.querySelector(sel)!)[prop];
      return {
        yellow: [...document.querySelectorAll('.hints-set *')].filter((e) => /rgb\(255, 216, 77\)/.test(getComputedStyle(e).backgroundColor)).length,
        oldChip: document.querySelectorAll('.hints-set .hk-label').length,
        letter: css('.hints-set .hl .lt', 'color'),
        kind: css('.hints-set .hl .kd', 'color'),
        labelBg: css('.hints-set .hl', 'backgroundColor'),
        capText: css('.hints-set .kr .cap-k', 'color'),
        capBg: css('.hints-set .kr .cap-k', 'backgroundColor'),
        legendLetter: css('.hints-set .leg .dot:not(.k)', 'backgroundColor'),
        legendKind: css('.hints-set .leg .dot.k', 'backgroundColor'),
      };
    });
    expect(m.yellow, 'no yellow chip in the hints part').toBe(0);
    expect(m.oldChip, 'the old yellow Shift+key chip is gone').toBe(0);
    expect(blue(m.letter), `preview letter ${m.letter} is blue`).toBe(true);
    expect(orange(m.kind), `preview kind key ${m.kind} is orange`).toBe(true);
    expect(blue(m.legendLetter) && orange(m.legendKind), 'the legend dots are the same blue and orange').toBe(true);
    expect(contrast(hex(m.letter), hex(m.labelBg))).toBeGreaterThanOrEqual(4.5);
    expect(contrast(hex(m.kind), hex(m.labelBg))).toBeGreaterThanOrEqual(4.5);
    expect(contrast(hex(m.capText), hex(m.capBg))).toBeGreaterThanOrEqual(4.5);
  });
}

test('hints_kbd_layout: three parts, two groups of kind keys, legend and a clean drawing', async ({ app, core }) => {
  const hints = await openHints(app, core);
  await expect(hints.getByRole('heading', { name: 'Prefix and hints' })).toBeVisible();
  await expect(hints.getByRole('heading', { name: 'Kind keys' })).toBeVisible();
  await expect(hints.getByRole('heading', { name: 'Keyboard', exact: true })).toBeVisible();
  // One card, two groups: the label starters, then the Shift filters. Not ten cards.
  await expect(hints.locator('.kl')).toHaveCount(2);
  await expect(hints.getByText('Starts the label. Type the key, then the number.')).toBeVisible();
  await expect(hints.getByText('Hold ⇧ with the key to keep hints on one kind only.')).toBeVisible();
  const names = (i: number) => hints.locator('.kl').nth(i).locator('.nm').allInnerTexts();
  expect(await names(0)).toEqual(['Projects', 'Sessions']);
  expect(await names(1)).toEqual(['Tabs', 'Left bar icons', 'Right bar icons', 'Panes and splits', 'Files and paths', 'URLs', 'Commit IDs (hashes)', 'Other']);
  await expect(hints.locator('.kl').nth(0).locator('.ex')).toHaveText(['p1 p2', 's1 s2']);
  await expect(hints.locator('.kl').nth(1).locator('.cap-k')).toHaveText(['⇧t', '⇧l', '⇧r', '⇧w', '⇧f', '⇧u', '⇧h', '⇧o']);
  await expect(hints.locator('.hk-chips, .hk-callouts, details.hk-adv')).toHaveCount(0);
  await expect(hints.getByText('Blue = hint letter')).toHaveCount(2); // over the preview and over the drawing
  await expect(hints.getByText('Orange = kind key')).toHaveCount(2);
  // Show hints and Copy with hints show their chord as caps, after the prefix.
  const show = hints.locator('.srow', { hasText: 'Show hints' }).locator('.cap-k');
  await expect(show).toHaveText(['⌃ .', '⌃ Space', 'F']);
  await expect(hints.locator('.srow', { hasText: 'Copy with hints' }).locator('.cap-k')).toHaveText(['⌃ .', '⌃ Space', 'Y']);
  // The drawing: four staggered rows, a letter dot under a key in the alphabet, a kind dot under a kind key, dim keys no label uses.
  const board = hints.getByRole('group', { name: 'Keyboard', exact: true });
  await expect(board.locator('.kw')).toHaveCount(4);
  await expect(board.locator('[data-code="KeyA"]')).toHaveAttribute('aria-label', 'a: hint letter');
  await expect(board.locator('[data-code="KeyT"]')).toHaveAttribute('aria-label', 't: hint letter, kind key for Tabs');
  await expect(board.locator('[data-code="KeyP"]')).toHaveAttribute('aria-label', 'p: kind key for Projects');
  await expect(board.locator('[data-code="Backquote"]')).toHaveClass(/off/);
  await expect(board.locator('[data-code="KeyA"] .dot')).toHaveCount(1);
  await expect(board.locator('[data-code="KeyT"] .dot')).toHaveCount(2);
});

test('hints_kbd_prefix: the segmented prefix sets the real prefix; Change opens the prefix recorder; both is the default', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const group = hints.getByRole('radiogroup', { name: 'Prefix' });
  await expect(group.getByRole('radio', { name: 'Both' })).toBeChecked();
  const caps = hints.locator('.srow', { hasText: 'Show hints' }).locator('.cap-k');
  await group.getByRole('radio', { name: '⌃ Space' }).check();
  await expect(caps).toHaveText(['⌃ Space', 'F']);
  await expect(app.locator('[data-command="prefix"] .ov')).toHaveCount(1); // the prefix card above says "changed"
  // The prefix really is Ctrl+Space now: it arms the hints, Ctrl+. does not.
  const layer = app.locator('.hints-layer');
  await app.keyboard.press('Control+Period');
  await app.keyboard.press('KeyF');
  await expect(layer).toHaveCount(0);
  await app.keyboard.press('Control+Space');
  await app.keyboard.press('KeyF');
  await expect(layer).toHaveCount(1); // the layer has no box of its own: its labels sit where their targets are
  await app.keyboard.press('Escape');
  await expect(layer).toHaveCount(0);
  await group.getByRole('radio', { name: '⌃ .', exact: true }).check();
  await expect(caps).toHaveText(['⌃ .', 'F']);
  await group.getByRole('radio', { name: 'Both' }).check();
  await expect(caps).toHaveText(['⌃ .', '⌃ Space', 'F']);
  await expect(app.locator('[data-command="prefix"] .ov')).toHaveCount(0); // back to the default: no override kept
  await hints.getByRole('button', { name: 'Change', exact: true }).click();
  await expect(app.locator('[data-command="prefix"][data-recording]')).toBeVisible();
});

test('hints_kbd_preview_live: typing in the preview narrows it, opens a target, Shift+key keeps one kind, Esc starts over', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const preview = hints.getByRole('group', { name: /Hint preview/ });
  const status = hints.locator('[data-preview-status]');
  const labels = (kind: string) => preview.locator(`.hl[data-hint-kind="${kind}"]`);
  await expect(status).toHaveText('All hints');
  await expect(labels('project')).toHaveText(['p1', 'p2']);
  await expect(labels('session')).toHaveText(['s1', 's2', 's3']);
  await expect(labels('tab')).toHaveText(['s1', 's2', 's3']);
  // The first key of a project, session or tab label is the kind key (orange); the rest is a hint letter (blue).
  await expect(labels('project').first().locator('span').first()).toHaveClass(/kd/);
  await expect(labels('project').first().locator('span').nth(1)).toHaveClass(/lt/);
  await expect(labels('left').first().locator('span').first()).toHaveClass(/lt/);

  await preview.focus();
  await app.keyboard.press('KeyS');
  await expect(status).toHaveText('Typed: s');
  await expect(preview.locator('.hl')).toHaveCount(6); // only the s labels stay: three sessions and their three tabs
  await expect(labels('session').first().locator('span').first()).toHaveClass(/dim/);
  await app.keyboard.press('Digit2');
  await expect(status).toHaveText('Opened login-page');
  await expect(preview.locator('[data-hit]')).toHaveCount(1);
  await expect(preview.locator('.hl')).toHaveCount(19 - 1); // back to every label (the pane has none)

  await app.keyboard.press('Escape');
  await expect(status).toHaveText('All hints');
  await expect(preview.locator('[data-hit]')).toHaveCount(0);

  await app.keyboard.press('Shift+KeyT');
  await expect(status).toHaveText('Tabs only');
  await expect(preview.locator('.hl')).toHaveText(['a', 'd', 'f']);
  await app.keyboard.press('Backspace');
  await expect(status).toHaveText('All hints');
  // A kind row filters the same way, marks its row and its key on the drawing, and a second click puts every kind back.
  const row = hints.locator('.kr[data-kind="url"]');
  await row.locator('.nm').click();
  await expect(row).toHaveClass(/on/);
  await expect(row.locator('.nm')).toHaveAttribute('aria-pressed', 'true');
  await expect(status).toHaveText('URLs only');
  await expect(preview.locator('.hl')).toHaveText(['a']);
  await expect(hints.locator('[data-code="KeyU"]')).toHaveClass(/sel/);
  await hints.getByRole('button', { name: 'Show all' }).click();
  await expect(status).toHaveText('All hints');
  await expect(hints.locator('.kr.on, .key.sel')).toHaveCount(0);
  await expect(preview).toBeFocused();
  // A modified key never opens anything: Cmd+S does not type into the preview.
  await app.keyboard.press('Meta+KeyS');
  await expect(status).toHaveText('All hints');
});

test('hints_kbd_preview_ime: a Korean-input key (keyCode 229, key Process) types by its key; a composing key does not', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const preview = hints.getByRole('group', { name: /Hint preview/ });
  const status = hints.locator('[data-preview-status]');
  const send = (init: KeyboardEventInit & { keyCode?: number }) => preview.evaluate((el, i) => el.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...i } as KeyboardEventInit)), init);
  await send({ key: 'Process', code: 'KeyS', keyCode: 229, isComposing: true });
  await expect(status).toHaveText('All hints'); // composing: the input method owns it
  await send({ key: 'Process', code: 'KeyS', keyCode: 229 });
  await expect(status).toHaveText('Typed: s'); // 229 alone is no reason to ignore the key (macOS sends it for every Korean key)
});

test('hints_kbd_kind_keys: a kind key is recorded from the keyboard, two kinds swap, a bad key is said, Esc leaves, Reset returns', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const cap = (kind: string) => hints.locator(`.kr[data-kind="${kind}"] .cap-k`);
  const status = hints.locator('.hk-msg');
  await expect(hints.getByRole('button', { name: 'Reset to defaults' })).toHaveCount(0);
  await cap('project').click();
  await expect(cap('project')).toHaveText('…');
  await app.keyboard.press('KeyW'); // w holds Panes and splits: the two swap
  await expect(status).toHaveText('Projects and Panes and splits swapped keys.');
  await expect(cap('project')).toHaveText('w');
  await expect(cap('pane')).toHaveText('⇧p');
  await expect(hints.locator('.kr[data-kind="project"] .ex')).toHaveText('w1 w2');
  await expect(hints.locator('[data-code="KeyW"] .dot[data-type="kind"]')).toHaveCount(1);
  // Not a drawn key: said, and nothing changes.
  await cap('tab').click();
  await app.keyboard.press('F1');
  await expect(status).toHaveText('“F1” is not a key on the keyboard shown here.');
  await expect(cap('tab')).toHaveText('⇧t');
  // Esc leaves the recording and keeps Settings open.
  await cap('tab').click();
  await app.keyboard.press('Escape');
  await expect(cap('tab')).toHaveText('⇧t');
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
  const reset = hints.getByRole('button', { name: 'Reset to defaults' });
  await expect(reset).toBeVisible();
  await reset.click();
  await expect(cap('project')).toHaveText('p');
  await expect(cap('pane')).toHaveText('⇧w');
  await expect(reset).toHaveCount(0);
});

test('hints_kbd_area_filter: an area lights the keys that label there and dims the rest', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const board = hints.locator('.kb');
  const hot = board.locator('.key.hot');
  await expect(hot).toHaveCount(0);
  await hints.getByRole('button', { name: 'Left', exact: true }).click();
  await expect(hints.getByRole('button', { name: 'Left', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(hot).toHaveCount(5); // a d f g q: the left bar's keys, the s of Sessions is a prefix and labels nothing alone
  await expect(board.locator('[data-code="KeyA"]')).toHaveClass(/hot/);
  await expect(board.locator('[data-code="KeyZ"]')).toHaveCSS('opacity', '0.38');
  await hints.getByRole('button', { name: 'Right', exact: true }).click();
  await expect(hot).toHaveCount(7); // j k l h u i o: p starts project labels
  await hints.getByRole('button', { name: 'Right', exact: true }).click();
  await expect(hot).toHaveCount(0);
  await expect(board.locator('[data-code="KeyZ"]')).toHaveCSS('opacity', '1');
});

test('hints_kbd_alphabet: keys toggle in the alphabet, the field checks what is typed, Esc and Reset put it back', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const field = hints.getByRole('textbox', { name: 'Hint alphabet' });
  const key = (code: string) => hints.locator(`[data-code="${code}"]`);
  const status = hints.locator('.hk-msg');
  const DEFAULT = 'asdfjklghewruiopqtyvcmnxzb1234567890';
  await expect(field).toHaveValue(DEFAULT);
  await expect(field).toHaveAttribute('spellcheck', 'false');
  await key('KeyZ').click();
  await expect(field).toHaveValue(DEFAULT.replace('z', ''));
  await expect(key('KeyZ')).toHaveClass(/off/);
  await expect(key('KeyZ')).toHaveAttribute('aria-label', 'z');
  await key('KeyZ').click();
  await expect(field).toHaveValue(`${DEFAULT.replace('z', '')}z`);
  // A key that starts project labels is not a hint letter.
  await key('KeyP').click();
  await expect(status).toHaveText('p starts the labels for Projects. Change it in Kind keys.');
  await expect(field).toHaveValue(`${DEFAULT.replace('z', '')}z`);
  // The field: two keys at least, no repeats, only drawn keys; the saved letters stay until a good value is typed.
  await field.fill('ab');
  await expect(field).toHaveValue('ab');
  await key('KeyA').click();
  await expect(status).toHaveText('Enter at least two keys. One key can make only one hint label.');
  await expect(status).toHaveAttribute('role', 'alert');
  await field.fill('aa');
  await expect(status).toContainText('listed twice');
  await field.fill('a!');
  await expect(status).toContainText('not a key');
  await field.press('Escape');
  await expect(field).toHaveValue('ab');
  await expect(status).toHaveText('');
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
  // An input method's Esc (it cancels the syllable being composed) belongs to the input method: the draft stays.
  await field.fill('a!');
  await field.evaluate((el) => el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', keyCode: 229, isComposing: true, bubbles: true, cancelable: true } as KeyboardEventInit)));
  await expect(field).toHaveValue('a!');
  // WebKit sends the same Esc with isComposing false and keyCode 229: it must not close Settings either.
  await field.evaluate((el) => el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', keyCode: 229, isComposing: false, bubbles: true, cancelable: true } as KeyboardEventInit)));
  await expect(field).toHaveValue('a!');
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
  await field.evaluate((el) => (el as HTMLInputElement).blur());
  await expect(field).toHaveValue('ab');
  const reset = hints.getByRole('button', { name: 'Reset to defaults' });
  await reset.click();
  await expect(field).toHaveValue(DEFAULT);
  await expect(reset).toHaveCount(0);
});

for (const width of [560, 1024]) {
  test(`hints_kbd_narrow_${width}: the hints part never scrolls sideways`, async ({ app, core }) => {
    const hints = await openHints(app, core);
    await app.setViewportSize({ width, height: 900 });
    await expect(hints.locator('.kb')).toBeVisible();
    const over = await app.evaluate(() => {
      const box = document.querySelector('.hints-set')!.getBoundingClientRect();
      const wide = [...document.querySelectorAll('.hints-set *')].filter((e) => {
        const r = e.getBoundingClientRect();
        // The mock window clips its own rows by design: its frame is checked, not what it clips.
        return r.width > 0 && r.right > box.right + 1 && !e.closest('.sr') && (!e.closest('.hp') || e.matches('.hp'));
      });
      return {
        page: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        body: [...document.querySelectorAll('.spage, .sbody')].map((e) => e.scrollWidth - e.clientWidth),
        wide: wide.map((e) => e.className || e.tagName),
      };
    });
    expect(over.page).toBe(0);
    expect(over.body.every((n) => n === 0)).toBe(true);
    expect(over.wide).toEqual([]);
  });
}

test('hints_kbd_drawing_is_no_hint_target: the live layer labels the page around the drawing and the preview, never them', async ({ app, core }) => {
  await openHints(app, core);
  await app.keyboard.press('Control+Space');
  await app.keyboard.press('KeyF');
  await expect(app.locator('.hints-layer')).toHaveCount(1);
  // The suite's seam (VITE_FEATURE_FIXTURES): the element each shown label names.
  const { all, inside } = await app.evaluate(() => {
    const shown = (window as unknown as { __hintTargets: { el: Element | null }[] }).__hintTargets;
    return { all: shown.length, inside: shown.filter((t) => t.el?.closest('.kb, .hp')).length };
  });
  expect(all).toBeGreaterThan(0);
  expect(inside, 'labels on a key of the drawing or in the mock window').toBe(0);
});

test('hints_kbd_kind_key_outside_click: a click anywhere outside the recording cap ends the recording', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const cap = hints.locator('.kr[data-kind="tab"] .cap-k');
  await cap.click();
  await expect(cap).toHaveText('…');
  // WebKit does not focus a button on click, so no blur ends the recording: the pointer must.
  await hints.locator('.kg').first().click();
  await expect(cap).toHaveText('⇧t');
  await expect(cap).toHaveAttribute('aria-pressed', 'false');
  // The next key is a key again, not a recording: it must not rebind the tab key.
  await app.keyboard.press('KeyW');
  await expect(cap).toHaveText('⇧t');
});

test('hints_kbd_prefix_change_clears_filter: Change on the prefix row clears a Shortcuts search that hides the prefix card', async ({ app, core }) => {
  const hints = await openHints(app, core);
  const search = app.getByRole('searchbox', { name: 'Search actions or keys' });
  await search.fill('zzzz-no-such-action');
  await expect(app.locator('[data-command="prefix"]')).toHaveCount(0);
  await hints.getByRole('button', { name: 'Change', exact: true }).click();
  await expect(search).toHaveValue('');
  await expect(app.locator('[data-command="prefix"][data-recording]')).toBeVisible();
  await expect(app.locator('[data-command="prefix"][data-recording]')).toBeInViewport();
});
