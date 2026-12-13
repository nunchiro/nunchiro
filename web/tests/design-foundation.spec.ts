// Browser verification for desktop web design foundation:
// - Native macOS selection & cursor defaults (chrome non-selectable, chat/code/inputs selectable, pointer on links only)
// - Tab close button hit area >= 20x20 while keeping .title at 36px and .tabw at 30px
// - Design Book v0.5 deep dark surface ladder & tool-symbol tokens in Light and Dark
// - PlanStrip arcspin animation kept and halted under prefers-reduced-motion
import { expect, openWindow, test } from './fixtures';
import { append, openChat, rec, test as chatTest } from './fixtures/chat/harness';
import { pickNunchiro } from './theme-harness';

chatTest('native_selection_cursor_and_chat_copy: chrome is non-selectable with default cursor; prose, code and composer select cleanly', async ({ page, chatCore: core }) => {
  const s = core.chat('demo');
  append(s.file, rec.assistant('Selectable prose with `inline_code` and a [doc link](https://example.com).'));
  await openChat(page, s.id);
  const prose = page.locator('.chat .md p').first();
  await expect(prose).toContainText('Selectable prose');
  await expect(page.locator('.chat .md a.mdlink').first()).toBeVisible();

  const styles = await page.evaluate(() => {
    const body = getComputedStyle(document.body);
    const btn = document.querySelector<HTMLElement>('.shead button, .tadd');
    const link = document.querySelector<HTMLElement>('.chat .md a.mdlink');
    const input = document.querySelector<HTMLElement>('.composer textarea');
    const md = document.querySelector<HTMLElement>('.chat .md');
    const code = document.querySelector<HTMLElement>('.chat .md code');
    return {
      bodySelect: body.userSelect,
      bodyCursor: body.cursor,
      btnCursor: btn ? getComputedStyle(btn).cursor : null,
      linkCursor: link ? getComputedStyle(link).cursor : null,
      inputSelect: input ? getComputedStyle(input).userSelect : null,
      inputCursor: input ? getComputedStyle(input).cursor : null,
      mdSelect: md ? getComputedStyle(md).userSelect : null,
      codeSelect: code ? getComputedStyle(code).userSelect : null,
    };
  });

  expect(styles.bodySelect).toBe('none');
  expect(styles.bodyCursor).toBe('default');
  expect(styles.btnCursor).toBe('default');
  expect(styles.linkCursor).toBe('pointer');
  expect(styles.inputSelect).toBe('text');
  expect(styles.inputCursor).toBe('text');
  expect(styles.mdSelect).toBe('text');
  expect(styles.codeSelect).toBe('text');

  // Prove text selection works in chat transcript prose.
  const selected = await page.evaluate(() => {
    const p = document.querySelector('.chat .md p');
    if (!p) return '';
    const range = document.createRange();
    range.selectNodeContents(p);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);
    return sel?.toString() ?? '';
  });
  expect(selected).toContain('Selectable prose');
});

test('tab_close_hit_area_and_v05_tokens: .tabw > .x is >= 20x20, .title stays 36px, and v0.5 dark/tool tokens resolve', async ({ app, core }) => {
  const p = core.project('demo');
  core.shell(p, 'alpha');
  core.shell(p, 'beta');
  await app.emulateMedia({ colorScheme: 'dark' });
  await pickNunchiro(app); // the v0.5 tokens are the Nunchiro Dark ones
  await openWindow(app);

  const tab = app.locator('.tabw').first();
  await tab.hover();
  const closeBtn = tab.locator('> .x');
  await expect(closeBtn).toBeVisible();
  const closeBox = (await closeBtn.boundingBox())!;
  const tabBox = (await tab.boundingBox())!;
  const titleBox = (await app.locator('.title').boundingBox())!;
  expect(closeBox.width).toBeGreaterThanOrEqual(20);
  expect(closeBox.height).toBeGreaterThanOrEqual(20);
  expect(Math.round(tabBox.height)).toBe(30);
  expect(Math.round(titleBox.height)).toBe(36);

  const readTokens = () =>
    app.evaluate(() => {
      const s = getComputedStyle(document.documentElement);
      const get = (k: string) => s.getPropertyValue(k).trim();
      return {
        page: get('--page'),
        panel: get('--panel'),
        raised: get('--raised'),
        line: get('--line'),
        toolCmd: get('--tool-cmd'),
        toolSkill: get('--tool-skill'),
        toolPlugin: get('--tool-plugin'),
        toolMcp: get('--tool-mcp'),
        statusMark: get('--status-mark'),
        motionSpin: get('--motion-spin'),
      };
    });

  const dark = await readTokens();
  expect(dark).toEqual({
    page: '#101114',
    panel: '#16181c',
    raised: '#1d2026',
    line: '#262a32',
    toolCmd: '#818cf8',
    toolSkill: '#d97757',
    toolPlugin: '#14b8a6',
    toolMcp: '#a78bfa',
    statusMark: '14px',
    motionSpin: '1s',
  });

  await app.emulateMedia({ colorScheme: 'light' });
  await expect(app.locator('html')).toHaveAttribute('data-theme', 'light');
  const light = await readTokens();
  expect(light).toMatchObject({
    page: '#f1f2f0',
    panel: '#fafaf9',
    line: '#e2e4e1',
    toolCmd: '#4f46e5',
    toolSkill: '#b85030',
    toolPlugin: '#0f766e',
    toolMcp: '#7c3aed',
  });
  expect(light.raised).toMatch(/^#fff(fff)?$/i);
});

chatTest('plan_strip_arcspin: PlanStrip running mark uses arcspin and stops under reduced motion', async ({ page, chatCore: core }) => {
  const s = core.chat('demo');
  append(
    s.file,
    rec.use('todo1', 'TodoWrite', {
      todos: [
        { content: 'Sync tokens', status: 'completed', activeForm: 'Syncing tokens' },
        { content: 'Verify arcspin', status: 'in_progress', activeForm: 'Verifying arcspin' },
      ],
    }),
  );
  await openChat(page, s.id);
  const head = page.locator('.pstrip .phead').first();
  await expect(head).toBeVisible();
  await head.click();
  const arc = page.locator('.pstrip .arc').first();
  await expect(arc).toBeVisible();
  await expect(arc).toHaveCSS('animation-name', 'arcspin');

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect(arc).toHaveCSS('animation-name', 'none');
});
