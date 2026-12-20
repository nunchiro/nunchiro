// Diff header, file headers, wrapped action menu, and Files search box in a narrow right slot (Dark and Light).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { ChatCore, expect, openChat, test } from './fixtures/chat/harness';

const git = (dir: string, ...args: string[]) =>
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'gc.auto=0', '-c', 'core.autocrlf=false', ...args], { encoding: 'utf8' });

const LONG_NAME = 'extremely-long-authentication-session-validator-implementation.ts';
const FILES = {
  'README.md': '# Demo\n',
  'src/authentication/providers/login.ts': 'export const a = 1;\n',
  'src/authentication/providers/tokens.ts': 'export const b = 1;\n',
  [`src/authentication/providers/${LONG_NAME}`]: 'export const c = 1;\n',
};

function diffSession(core: ChatCore, label = 'narrow-slot-session-label-check') {
  const dir = core.project('diff-narrow');
  git(dir, 'init', '-q', '-b', 'feature/auth-polish');
  const write = (files: Record<string, string>) => {
    for (const [p, body] of Object.entries(files)) {
      fs.mkdirSync(path.dirname(path.join(dir, p)), { recursive: true });
      fs.writeFileSync(path.join(dir, p), body);
    }
  };
  write(FILES);
  git(dir, 'add', '-A');
  git(dir, 'commit', '-q', '-m', 'init');
  const s = core.chat(label, true, false, 'diff-narrow');
  write({
    'README.md': '# Demo updated\n',
    'src/authentication/providers/login.ts': 'export const a = 2;\n',
    'src/authentication/providers/tokens.ts': 'export const b = 2;\n',
    [`src/authentication/providers/${LONG_NAME}`]: 'export const c = 2;\n',
  });
  return s;
}

const diffDock = (page: Page) => page.getByRole('complementary', { name: 'Diff' });
const THEMES = ['dark', 'light'] as const;

test('diff_header_controls_and_file_names_fit_a_narrow_slot', async ({ page, chatCore }) => {
  const s = diffSession(chatCore);
  await openChat(page, s.id);
  await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  const dock = diffDock(page);
  await expect(dock).toBeVisible();
  const readme = dock.getByRole('region', { name: /Diff of README\.md/ });
  const login = dock.getByRole('region', { name: /Diff of .*login\.ts/ });
  const tokens = dock.getByRole('region', { name: /Diff of .*tokens\.ts/ });
  const longFile = dock.getByRole('region', { name: new RegExp(`Diff of .*${LONG_NAME.replace('.', '\\.')}`) });
  await expect(login).toBeVisible();
  await expect(tokens).toBeVisible();

  for (const theme of THEMES) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
    for (const width of [250, 264, 360, 390, 420, 520]) {
      const at = `${theme} ${width}px`;
      await page.locator('.sbar.r').evaluate((el, w) => (el.style.width = `${w}px`), width);
      const slot = await dock.evaluate((el) => ({ w: Math.round(el.getBoundingClientRect().width), over: el.getBoundingClientRect().right - el.closest('.sbar')!.getBoundingClientRect().right }));
      expect(slot.over, `${at} panel stays inside its slot`).toBeLessThanOrEqual(0.5);
      expect(slot.w, `${at} slot width`).toBeGreaterThanOrEqual(width - 20);
      // Header, strip, and every scope/content control stay inside the panel without horizontal scroll.
      const bad = await dock.evaluate((root) => {
        const r = root.getBoundingClientRect();
        const out: string[] = [];
        const sel = '.ph button, .ph .dbase, .dstrip button, .dstrip .dvcnt, .dstrip .seg, .dstrip .dscope';
        for (const el of root.querySelectorAll<HTMLElement>(sel)) {
          const b = el.getBoundingClientRect();
          const name = (el.textContent || el.getAttribute('aria-label') || '').trim().slice(0, 24);
          if (b.width === 0 || b.height === 0) out.push(`${name}: hidden`);
          else if (b.right > r.right + 0.5 || b.left < r.left - 0.5) out.push(`${name}: ${Math.round(b.left)}..${Math.round(b.right)} outside ${Math.round(r.left)}..${Math.round(r.right)}`);
        }
        for (const el of root.querySelectorAll<HTMLElement>('.ph, .dstrip, .ph .dgit, .ph .r')) if (el.scrollWidth > el.clientWidth) out.push(`${el.className} scrolls: ${el.scrollWidth} > ${el.clientWidth}`);
        return out;
      });
      expect(bad, at).toEqual([]);
      for (const name of ['All files', 'One file', 'Diff', 'Full file']) await expect(dock.getByRole('button', { name, exact: true }), `${at} ${name}`).toBeVisible();
      await expect(dock.locator('[data-viewed-count]'), at).toBeVisible();

      if (width < 360) continue; // a file name is shortened there; every control above still fits
      // Nested file headers show filename first in primary text colour, followed by muted folder path.
      for (const [file, name] of [[login, 'login.ts'], [tokens, 'tokens.ts']] as const) {
        const head = file.locator('.fhead');
        const nm = head.locator('.dpath .dpath-name');
        const dir = head.locator('.dpath .dpath-dir');
        await expect(nm, `${at} ${name}`).toHaveText(name);
        await expect(dir, `${at} ${name} dir`).toHaveText('src/authentication/providers');
        const cut = await nm.evaluate((e) => e.scrollWidth - e.clientWidth);
        expect(cut, `${at} ${name} cut`).toBeLessThanOrEqual(0);
        const [h, n, v, o] = await Promise.all(
          [head, nm, head.locator('.dviewed'), head.locator('.dopen')].map((l) => l.evaluate((e) => e.getBoundingClientRect().right)),
        );
        expect(n, `${at} ${name} name inside head`).toBeLessThanOrEqual(h);
        expect(o, `${at} open inside head`).toBeLessThanOrEqual(h + 0.5);
        expect(v, `${at} viewed inside head`).toBeLessThanOrEqual(h + 0.5);
        const info = await head.locator('.dpath').evaluate((e) => {
          const children = [...e.children];
          const nc = getComputedStyle(children[0]).color;
          const dc = getComputedStyle(children[1]).color;
          return { order: children.map((c) => c.className), sameColour: nc === dc };
        });
        expect(info.order[0]).toContain('dpath-name');
        expect(info.order[1]).toContain('dpath-dir');
        expect(info.sameColour, `${at} name and folder use distinct colours`).toBe(false);
      }

      // Root-level file has no folder span and no stray slash.
      if (await readme.count()) {
        await expect(readme.locator('.dpath .dpath-name')).toHaveText('README.md');
        await expect(readme.locator('.dpath .dpath-dir')).toHaveCount(0);
      }
      // Very long filename ellipsizes cleanly without pushing Viewed or Open past the header edge.
      if (await longFile.count()) {
        const head = longFile.locator('.fhead');
        const [h, v, o] = await Promise.all([head, head.locator('.dviewed'), head.locator('.dopen')].map((l) => l.evaluate((e) => e.getBoundingClientRect().right)));
        expect(v, `${at} long file viewed inside head`).toBeLessThanOrEqual(h + 0.5);
        expect(o, `${at} long file open inside head`).toBeLessThanOrEqual(h + 0.5);
      }
    }
  }
});

test('diff_opens_at_a_share_of_the_window', async ({ page, chatCore }) => {
  const s = diffSession(chatCore);
  for (const [window, want] of [[1920, 560], [1440, 416], [1366, 388]] as const) {
    await page.setViewportSize({ width: window, height: 900 });
    await openChat(page, s.id);
    if (!(await diffDock(page).isVisible())) await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
    await expect(diffDock(page)).toBeVisible();
    await expect.poll(async () => Math.round((await page.locator('.sbar.r').boundingBox())!.width), { message: `${window} px window` }).toBe(want);
    await expect(page.locator('.sbar.l'), `${window} px window keeps the project tree`).not.toHaveAttribute('data-folded');
    await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  }
});

test('wrapped_diff_way_menu_stays_inside_narrow_panel', async ({ page, chatCore }) => {
  const s = diffSession(chatCore, 'very-long-session-label-for-wrapping-row');
  await openChat(page, s.id);
  await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  const dock = diffDock(page);
  await expect(dock).toBeVisible();
  await page.locator('.sbar.r').evaluate((el) => (el.style.width = '360px'));
  const wayBtn = dock.locator('.ph .dway');
  await expect(wayBtn).toBeVisible();
  await wayBtn.click();
  const menu = dock.locator('.ph .dway-menu');
  await expect(menu).toBeVisible();
  const bounds = await dock.evaluate((root) => {
    const r = root.getBoundingClientRect();
    const m = root.querySelector('.ph .dway-menu')!.getBoundingClientRect();
    return { left: m.left, right: m.right, panelLeft: r.left, panelRight: r.right };
  });
  expect(bounds.left, 'WayMenu left edge stays inside Diff panel').toBeGreaterThanOrEqual(bounds.panelLeft - 0.5);
  expect(bounds.right, 'WayMenu right edge stays inside Diff panel').toBeLessThanOrEqual(bounds.panelRight + 0.5);
});

test('files_search_box_is_one_border', async ({ page, chatCore }) => {
  const s = diffSession(chatCore);
  await openChat(page, s.id);
  await page.getByRole('button', { name: 'Files', exact: true }).click();
  const files = page.getByRole('complementary', { name: 'Files' });
  const input = files.getByRole('textbox', { name: 'Search files' });
  await expect(input).toBeVisible();
  for (const theme of THEMES) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
    const colors: string[] = [];
    for (const focus of [false, true]) {
      if (focus) await input.focus();
      else await input.evaluate((e) => (e as HTMLElement).blur());
      const inner = await input.evaluate((e) => {
        const c = getComputedStyle(e);
        return { border: c.borderTopWidth, shadow: c.boxShadow, outline: c.outlineStyle, bg: c.backgroundColor, radius: c.borderTopLeftRadius };
      });
      const at = `${theme} focus=${focus}`;
      expect(inner.border, at).toBe('0px');
      expect(inner.shadow, at).toBe('none');
      expect(inner.outline, at).toBe('none');
      expect(inner.bg, at).toBe('rgba(0, 0, 0, 0)');
      expect(inner.radius, at).toBe('0px');
      const outer = await input.evaluate((e) => {
        const c = getComputedStyle(e.parentElement!);
        return { width: c.borderTopWidth, color: c.borderTopColor };
      });
      expect(outer.width, at).toBe('1px');
      colors.push(outer.color);
    }
    expect(colors[1], `${theme} wrapper border colour changes on :focus-within`).not.toBe(colors[0]);
  }
});
