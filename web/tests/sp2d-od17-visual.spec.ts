// Diff header, file headers and the Files search box in a narrow right slot (Dark and Light).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { ChatCore, expect, openChat, test } from './fixtures/chat/harness';

const git = (dir: string, ...args: string[]) =>
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'gc.auto=0', '-c', 'core.autocrlf=false', ...args], { encoding: 'utf8' });

const FILES = { 'src/authentication/providers/login.ts': 'export const a = 1;\n', 'src/authentication/providers/tokens.ts': 'export const b = 1;\n' };

function twoFileSession(core: ChatCore) {
  const dir = core.project('od17');
  git(dir, 'init', '-q');
  const write = (files: Record<string, string>) => {
    for (const [p, body] of Object.entries(files)) {
      fs.mkdirSync(path.dirname(path.join(dir, p)), { recursive: true });
      fs.writeFileSync(path.join(dir, p), body);
    }
  };
  write(FILES);
  git(dir, 'add', '-A');
  git(dir, 'commit', '-q', '-m', 'init');
  const s = core.chat('od17');
  write({ 'src/authentication/providers/login.ts': 'export const a = 2;\n', 'src/authentication/providers/tokens.ts': 'export const b = 2;\n' });
  return s;
}

const diffDock = (page: Page) => page.getByRole('complementary', { name: 'Diff' });
const THEMES = ['dark', 'light'] as const;

test('diff_header_controls_and_file_names_fit_a_narrow_slot', async ({ page, chatCore }) => {
  const s = twoFileSession(chatCore);
  await openChat(page, s.id);
  await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  const dock = diffDock(page);
  await expect(dock).toBeVisible();
  const login = dock.getByRole('region', { name: /Diff of .*login\.ts/ });
  const tokens = dock.getByRole('region', { name: /Diff of .*tokens\.ts/ });
  await expect(login).toBeVisible();
  await expect(tokens).toBeVisible();

  for (const theme of THEMES) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
    for (const width of [360, 390, 420, 520]) {
      const at = `${theme} ${width}px`;
      await page.locator('.sbar.r').evaluate((el, w) => (el.style.width = `${w}px`), width); // the real right slot, not the panel inside it
      const slot = await dock.evaluate((el) => ({ w: Math.round(el.getBoundingClientRect().width), over: el.getBoundingClientRect().right - el.closest('.sbar')!.getBoundingClientRect().right }));
      expect(slot.over, `${at} panel stays inside its slot`).toBeLessThanOrEqual(0.5);
      expect(slot.w, `${at} slot width`).toBeGreaterThanOrEqual(width - 20);
      // Fix now 1 and 2: the head, the strip and every control stay inside the panel (no clip, no scroll).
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
      // Fix now 3: each file header names the file in full; only the folder in front of it may shrink.
      for (const [file, name] of [[login, 'login.ts'], [tokens, 'tokens.ts']] as const) {
        const head = file.locator('.fhead');
        const nm = head.locator('.dpath .dpath-name');
        await expect(nm, `${at} ${name}`).toHaveText(name);
        const cut = await nm.evaluate((e) => e.scrollWidth - e.clientWidth);
        expect(cut, `${at} ${name} cut`).toBeLessThanOrEqual(0);
        const [h, n, v, o] = await Promise.all(
          [head, nm, head.locator('.dviewed'), head.locator('.dopen')].map((l) => l.evaluate((e) => e.getBoundingClientRect().right)),
        );
        expect(n, `${at} ${name} name inside head`).toBeLessThanOrEqual(h);
        expect(o, `${at} open inside head`).toBeLessThanOrEqual(h + 0.5);
        expect(v, `${at} viewed inside head`).toBeLessThanOrEqual(h + 0.5);
        // The name comes before the folder, in the primary text colour.
        const order = await head.locator('.dpath').evaluate((e) => [...e.children].map((c) => c.className));
        expect(order[0]).toContain('dpath-name');
      }
    }
  }
});

test('files_search_box_is_one_border', async ({ page, chatCore }) => {
  const s = twoFileSession(chatCore);
  await openChat(page, s.id);
  await page.getByRole('button', { name: 'Files', exact: true }).click();
  const files = page.getByRole('complementary', { name: 'Files' });
  const input = files.getByRole('textbox', { name: 'Search files' });
  await expect(input).toBeVisible();
  for (const theme of THEMES) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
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
      // The one outer border is the wrapper's.
      const outer = await input.evaluate((e) => getComputedStyle(e.parentElement!).borderTopWidth);
      expect(outer, at).toBe('1px');
    }
  }
});
