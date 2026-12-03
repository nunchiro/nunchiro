// Esc closes the command palette however soon it comes after the palette opened, also while snapshots re-render the
// window (ended-session-actions restart_one_rule failed about one run in two: the palette stayed open after Esc).
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';

test('palette_escape_at_once: Esc right after ⌘K closes the palette, every time', async ({ app, core }) => {
  const p = core.project('demo');
  for (const l of ['one', 'two', 'three']) core.shell(p, l);
  await openWindow(app);
  const palette = app.getByRole('dialog', { name: 'Command palette' });
  const stuck: number[] = [];
  for (let i = 0; i < 40; i++) {
    await app.keyboard.press('Meta+KeyK');
    await expect(palette).toBeVisible();
    await app.keyboard.press('Escape');
    if (!(await palette.count().then((n) => n === 0)) && !(await palette.waitFor({ state: 'detached', timeout: 1000 }).then(() => true, () => false))) {
      stuck.push(i);
      await app.keyboard.press('Escape');
      await expect(palette).toHaveCount(0);
    }
  }
  expect(stuck, 'presses after which Esc left the palette open').toEqual([]);
});

// The palette's code loads on its first open. What is typed meanwhile is the search, never input for what had the focus.
test('palette_keeps_keys_typed_while_it_loads: nothing reaches the focused terminal; Esc then gives it the focus back', async ({ app, core }) => {
  const s = core.shell(core.project('demo'), 'one');
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await app.route('**/assets/Palette-*.js', async (r) => (await held, r.continue()));
  await openWindow(app);
  await app.locator(`.tab[data-tab="${s.id}"]`).click();
  const terminal = app.locator(`.term[data-session="${s.id}"] textarea`);
  await terminal.focus();
  await app.keyboard.press('Meta+KeyK');
  await expect(terminal).not.toBeFocused();
  await app.keyboard.type('zqfont');
  release();
  const search = app.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox');
  await expect(search).toHaveValue('zqfont');
  await expect(search).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(terminal).toBeFocused();
  await app.keyboard.type('echo after-palette');
  await expect.poll(() => core.read(s.id)).toContain('echo after-palette');
  expect(core.read(s.id)).not.toContain('zqfont');
});

/** Holds the palette's code on its way, so a test can act before the palette is there. */
async function holdPalette(app: Page) {
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await app.route('**/assets/Palette-*.js', async (r) => (await held, r.continue()));
  return release;
}

// Ticket 535 holds while the palette loads too: Esc closes without acting, so a native page the palette was opened from
// gets its keys back.
test('palette_escape_while_loading: Esc before the code arrives closes as the open palette does, page keys included', async ({ app, core }) => {
  await app.addInitScript(() => {
    const w = window as unknown as { __calls: { cmd: string; args: unknown }[]; __TAURI_INTERNALS__: unknown };
    w.__calls = [];
    w.__TAURI_INTERNALS__ = { transformCallback: () => 0, invoke: async (cmd: string, args: unknown) => void w.__calls.push({ cmd, args }) };
  });
  const refocused = () => app.evaluate(() => (window as unknown as { __calls: { cmd: string; args: unknown }[] }).__calls.filter((c) => c.cmd === 'browser_refocus').map((c) => c.args));
  const s = core.shell(core.project('demo'), 'one');
  const release = await holdPalette(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${s.id}"]`).click();
  const terminal = app.locator(`.term[data-session="${s.id}"] textarea`);
  await terminal.focus();
  await app.keyboard.press('Meta+KeyK');
  await expect(app.locator('input.sr:focus')).toBeVisible();
  const before = (await refocused()).length;
  await app.keyboard.press('Escape');
  await expect(terminal).toBeFocused();
  await expect.poll(async () => (await refocused()).slice(before)).toEqual([{ back: true }]);
  release();
  await expect(app.getByRole('dialog', { name: 'Command palette' })).toHaveCount(0);
});

// An IME composes a syllable across several keys: swapping the waiting field for the palette meanwhile would break it.
test('palette_waits_for_composition: a syllable still composing when the code arrives stays in one field and ends up in the search', async ({ app }) => {
  const release = await holdPalette(app);
  await openWindow(app);
  await app.keyboard.press('Meta+KeyK');
  const waiting = app.locator('input.sr:focus');
  await waiting.dispatchEvent('compositionstart');
  await app.keyboard.insertText('하');
  const arrived = app.waitForEvent('requestfinished', (r) => /\/assets\/Palette-.*\.js/.test(r.url()));
  release();
  await arrived;
  await app.waitForTimeout(500); // nothing to wait for: the swap, if it came, would be here by now
  const palette = app.getByRole('dialog', { name: 'Command palette' });
  await expect(palette).toHaveCount(0);
  await waiting.fill('한');
  await waiting.dispatchEvent('compositionend');
  await expect(palette.getByRole('combobox')).toHaveValue('한');
  await expect(palette.getByRole('combobox')).toBeFocused();
});
