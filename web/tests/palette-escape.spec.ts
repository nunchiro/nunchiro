// Esc closes the command palette however soon it comes after the palette opened, also while snapshots re-render the
// window (ended-session-actions restart_one_rule failed about one run in two: the palette stayed open after Esc).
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
