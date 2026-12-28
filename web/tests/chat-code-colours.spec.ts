// Finished code blocks in Markdown have the theme's syntax colours (chat/codeColours.ts). They are painted as CSS custom
// highlights, so these tests read the registered ranges, and the pixels where the colour itself matters.
// SHOTS_DIR=<dir> also saves a picture per theme.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page, WebSocketRoute } from '@playwright/test';
import { THEMES } from '../src/themes/catalog/catalog.gen';
import { STONE_LIGHT_PICK, WARM_CHARCOAL_PICK } from '../src/themes/claude-studio';
import { parseGhostty } from '../src/themes/ghostty';
import { DARK_PICK, LIGHT_PICK, type ThemePick } from '../src/themes/nunchiro';
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';
import { expect as filesExpect, test as filesTest } from './fixtures';
import { openFile, setup as filesSetup, view as fileView } from './fixtures/files/harness';

test.use({ deviceScaleFactor: 2 });

const RUST = '/// Adds one entry; the lock covers the read too.\npub fn add(&self, entry: Entry) -> Result<usize> {\n    let mut list = self.lock.write()?;\n    list.push(entry);\n    if list.len() > 500 {\n        warn!("list is long: {}", list.len());\n    }\n    store::save(&self.path, &list)\n}';
const TSX = "const n = await api.add({ name: 'mini', at: Date.now() });\nsetCount(n); // the new total";
const fence = (lang: string, code: string) => `\`\`\`${lang}\n${code}\n\`\`\``;
const ANSWER = [
  'The test fails because two saves can run at the same time. Both read the old list, and the second save drops the first entry.',
  'I moved the read inside the lock:',
  fence('rust', RUST),
  'The window calls it like this:',
  fence('tsx', TSX),
  'To check it yourself:',
  fence('bash', 'cargo test -p store --test add -- --nocapture | tail -5'),
  'The old file stays readable, so no one has to convert anything. A save now takes about 2 ms longer.',
].join('\n\n');

/** The coloured pieces of a block, as [role, text] in the order of the text. */
const painted = (block: Locator) =>
  block.evaluate((el) => {
    const out: [number, string, string][] = [];
    CSS.highlights.forEach((all, role) =>
      all.forEach((r) => {
        if (el.contains(r.startContainer)) out.push([r.startOffset, role, r.startContainer.textContent!.slice(r.startOffset, r.endOffset)]);
      }),
    );
    return out.sort((a, b) => a[0] - b[0]).map(([, role, text]) => [role, text]);
  });
// The first block loads the highlighter and its grammar: seconds on a cold, slow WebKit runner.
const coloured = (block: Locator) => expect.poll(async () => (await painted(block)).length, { timeout: 15_000 }).toBeGreaterThan(0);
const blocks = (page: Page, id: string) => chat(page, id).locator('.codeblk');

test('chat_code_colours_after_the_fence_closes: plain while the block arrives, then coloured once', async ({ page, chatCore }) => {
  // The core sends whole messages today: the socket is proxied, and one message grows under the same cursor.
  let feed: WebSocketRoute | undefined;
  let last: { events: { cursor: number; data: { kind: string; role?: string; text?: string } }[] } | undefined;
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : {};
      const got = msg.response?.Ok?.page ?? (msg.event === 'chat' ? msg.page : undefined);
      if (got?.events?.length) [feed, last] = [ws, got];
      ws.send(raw);
    });
  });
  const s = chatCore.chat('grow');
  const head = 'Look:\n\n';
  // A finished block first: with its grammar loaded, a block that is coloured too early shows it within the waits below.
  append(s.file, rec.user('go'), rec.assistant(fence('ts', "'warm'")), rec.user('more'), rec.assistant(`${head}\`\`\`ts\nconst`));
  chatCore.hook(s.id, 'UserPromptSubmit'); // the turn runs
  await openChat(page, s.id);
  await coloured(blocks(page, s.id).first());
  const block = blocks(page, s.id).last();
  await expect(block).toContainText('const');
  await expect(chat(page, s.id).locator('.wtime')).toBeVisible();
  const say = (text: string) => {
    const e = last!.events.findLast((x) => x.data.role === 'assistant')!;
    feed!.send(JSON.stringify({ event: 'chat', session: s.id, page: { ...last, events: [{ ...e, data: { ...e.data, text: head + text } }] } }));
  };
  // The last two end in a line that looks like the closing fence and is code: indented by four, or quoted.
  for (const more of ['const a', 'const a = 1;', "const a = 1;\nconst b = 'x';", 'const a = 1;\n    ```', 'const a = 1;\n> ```']) {
    say(`\`\`\`ts\n${more}`);
    await expect(block.locator('code')).toContainText(more);
    await page.waitForTimeout(200);
    expect(await painted(block)).toEqual([]);
  }
  const closed = fence('ts', "const a = 1;\nconst b = 'x';\n    ```"); // the real fence after a line that looks like one
  say(closed);
  await coloured(block);
  expect((await painted(block)).filter(([role]) => role === 'syn-keyword').map(([, text]) => text)).toEqual(['const', '=', 'const', '=']);
  expect(await painted(block)).toContainEqual(['syn-string', "'x'"]);
  // Words after the block: the same ranges stay, so it is not tokenised or painted again.
  const ranges = () => [...CSS.highlights.get('syn-keyword')!];
  expect(await page.evaluate(`(window.__was = (${ranges})()).length`)).toBe(4);
  for (const more of [' And', ' And then', ' And then more.']) say(`${closed}\n\n${more}`);
  await expect(chat(page, s.id)).toContainText('And then more.');
  expect(await page.evaluate(`(${ranges})().map((r) => window.__was.indexOf(r))`)).toEqual([0, 1, 2, 3]);
});

test('chat_code_colours_without_a_closing_fence: an answer that ended counts as finished', async ({ page, chatCore }) => {
  const s = chatCore.chat('cut');
  append(s.file, rec.user('go'), rec.assistant('```ts\nconst a = 1;'));
  chatCore.hook(s.id, 'UserPromptSubmit');
  await openChat(page, s.id);
  const block = blocks(page, s.id).first();
  await expect(chat(page, s.id).locator('.wtime')).toBeVisible();
  await page.waitForTimeout(500);
  expect(await painted(block)).toEqual([]);
  chatCore.hook(s.id, 'Stop');
  await coloured(block);
});

test('chat_code_colours_keep_the_block: same height, lines, selection and copied text', async ({ page, chatCore }) => {
  await page.addInitScript(() => {
    const w = window as unknown as { __clip: string[] };
    w.__clip = [];
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (t: string) => void w.__clip.push(t) } });
  });
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route(/\/assets\/highlight-.*\.js/, async (r) => (await held, r.continue()));
  const s = chatCore.chat('same');
  append(s.file, rec.user('go'), rec.assistant(ANSWER), rec.end());
  await openChat(page, s.id);
  const block = blocks(page, s.id).first();
  await expect(block).toBeVisible();
  const look = () =>
    block.evaluate((el) => {
      const code = el.querySelector('code')!;
      const lines = document.createRange();
      lines.selectNodeContents(code);
      return { height: el.getBoundingClientRect().height, width: code.getBoundingClientRect().width, lines: new Set([...lines.getClientRects()].map((r) => Math.round(r.top))).size, text: code.textContent, selected: String(getSelection()) };
    });
  await block.evaluate((el) => {
    const text = el.querySelector('code')!.firstChild!;
    getSelection()!.setBaseAndExtent(text, 4, text, 90);
  });
  const before = await look();
  expect(before.selected).toHaveLength(86);
  expect(await painted(block)).toEqual([]);
  release();
  await coloured(block);
  expect(await look()).toEqual(before);
  await block.getByRole('button', { name: 'Copy', exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __clip: string[] }).__clip)).toEqual([RUST]);
});

test('chat_code_colours_plain_blocks: an unknown language, none, and a very long block stay plain', async ({ page, chatCore }) => {
  const s = chatCore.chat('plain');
  const long = 'const a = 1;\n'.repeat(4000);
  append(s.file, rec.user('go'), rec.assistant([fence('nolang', TSX), fence('', TSX), fence('constructor', TSX), fence('ts', TSX), fence('Rust,ignore', RUST)].join('\n\n')), rec.end());
  append(s.file, rec.user('long'), rec.assistant(`${fence('ts', long)}\n\n${fence('js', TSX)}`), rec.end());
  await openChat(page, s.id);
  const of = (lang: string) => blocks(page, s.id).filter({ has: page.locator('.ch2 > span', { hasText: new RegExp(`^${lang}$`) }) });
  // The chat opens at its end: the block after the long one is in view.
  await coloured(of('js'));
  expect(await painted(of('ts').last())).toEqual([]);
  await chat(page, s.id).locator('.cscroll').evaluate((el) => (el.scrollTop = 0));
  await coloured(of('ts').first());
  await coloured(of('Rust,ignore'));
  for (const lang of ['nolang', 'code', 'constructor']) expect(await painted(of(lang)), lang).toEqual([]);
});

test('chat_code_colours_without_the_api: a WebKit with no CSS.highlights shows the block plain, with no error', async ({ page, chatCore }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  // The getter says when the window asked, so the check does not run before the colours would have come.
  await page.addInitScript(() => Object.defineProperty(CSS, 'highlights', { configurable: true, get: () => void ((window as unknown as { __asked: boolean }).__asked = true) }));
  const s = chatCore.chat('old');
  append(s.file, rec.user('go'), rec.assistant(ANSWER), rec.end());
  await openChat(page, s.id);
  await expect.poll(() => page.evaluate(() => (window as unknown as { __asked?: boolean }).__asked), { timeout: 15_000 }).toBe(true);
  await page.waitForTimeout(300);
  const block = blocks(page, s.id).first();
  await expect(block).toBeVisible();
  expect(await block.locator('code').evaluate((e) => e.textContent!.trimEnd())).toBe(RUST);
  expect(errors).toEqual([]);
});

/** The token's colour, the block's real background behind it, and how near the block's pixels come to the colour (0 = met). */
async function role(block: Locator, name: string) {
  const png = (await block.screenshot({ animations: 'disabled' })).toString('base64');
  return block.evaluate(
    async (el, [name, png]) => {
      const rgba = (c: string) => {
        const g = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d')!;
        g.fillStyle = c;
        g.fillRect(0, 0, 1, 1);
        const d = g.getImageData(0, 0, 1, 1).data;
        return [d[0], d[1], d[2], d[3] / 255];
      };
      const lum = (c: number[]) => {
        const f = (v: number) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
        return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
      };
      const probe = el.appendChild(Object.assign(document.createElement('i'), { style: `color: var(--${name})` }));
      const fg = rgba(getComputedStyle(probe).color);
      probe.remove();
      const stack: number[][] = [];
      for (let e: Element | null = el; e; e = e.parentElement) {
        const c = rgba(getComputedStyle(e).backgroundColor);
        stack.push(c);
        if (c[3] === 1) break;
      }
      const bg = stack.reduceRight((under, c) => [0, 1, 2].map((i) => c[i] * c[3] + under[i] * (1 - c[3])), [255, 255, 255]);
      const [x, y] = [lum(fg), lum(bg)];
      const img = new Image();
      img.src = `data:image/png;base64,${png}`;
      await img.decode();
      const g = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height }).getContext('2d')!;
      g.drawImage(img, 0, 0);
      const d = g.getImageData(0, 0, img.width, img.height).data;
      let off = Infinity;
      for (let i = 0; i < d.length; i += 4) off = Math.min(off, Math.hypot(d[i] - fg[0], d[i + 1] - fg[1], d[i + 2] - fg[2]));
      return { fg: fg.slice(0, 3).join(), ratio: (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05), off };
    },
    [name, png] as const,
  );
}
const NEAR = 24; // of 441: antialiasing, not another colour

test('chat_code_colours_follow_a_theme_change: light to dark recolours without a reload', async ({ page, chatCore }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  const s = chatCore.chat('switch');
  append(s.file, rec.user('go'), rec.assistant(ANSWER), rec.end());
  await openChat(page, s.id);
  const block = blocks(page, s.id).first();
  await coloured(block);
  const light = await role(block, 'syn-keyword');
  expect(light.off).toBeLessThan(NEAR);
  await page.evaluate(() => ((window as unknown as { __same: boolean }).__same = true));
  await page.emulateMedia({ colorScheme: 'dark' });
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await expect.poll(async () => (await role(block, 'syn-keyword')).off).toBeLessThan(NEAR);
  expect((await role(block, 'syn-keyword')).fg).not.toBe(light.fg);
  expect(await page.evaluate(() => (window as unknown as { __same?: boolean }).__same)).toBe(true);
});

const DRACULA = parseGhostty('background = #282a36\nforeground = #f8f8f2\npalette = 1=#ff5555\npalette = 2=#50fa7b\npalette = 3=#f1fa8c\npalette = 4=#bd93f9\npalette = 5=#ff79c6\npalette = 6=#8be9fd\n');
const PICKS: ThemePick[] = [
  STONE_LIGHT_PICK,
  WARM_CHARCOAL_PICK,
  LIGHT_PICK,
  DARK_PICK,
  { id: 'catalog:Catppuccin Latte', name: 'Catppuccin Latte', colors: parseGhostty(THEMES['Catppuccin Latte']) },
  { id: 'catalog:Catppuccin Mocha', name: 'Catppuccin Mocha', colors: parseGhostty(THEMES['Catppuccin Mocha']) },
  { id: 'imported:Dracula', name: 'Dracula', colors: DRACULA },
];
for (const pick of PICKS)
  test(`chat_code_colours_read_on_the_block: ${pick.name}`, async ({ page, chatCore }) => {
    await page.addInitScript((p) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: p })), pick);
    const s = chatCore.chat('store-fix');
    append(s.file, rec.user('Why does the save test fail sometimes?'), rec.assistant(ANSWER), rec.end());
    await openChat(page, s.id);
    const all = blocks(page, s.id);
    for (const i of [0, 1, 2]) await coloured(all.nth(i));
    // The first line of a grammar compiles its patterns, slowly in WebKit: the whole line has its own colours all the same.
    expect(await painted(all.nth(1))).toEqual(expect.arrayContaining([['syn-string', "'mini'"], ['syn-const', 'Date'], ['syn-func', 'setCount']]));
    const seen: string[] = [];
    for (const name of ['syn-keyword', 'syn-string', 'syn-func', 'syn-const', 'syn-type', 'syn-comment', 'syn-punct']) {
      const r = await role(all.first(), name);
      seen.push(`${name.slice(4)} ${r.ratio.toFixed(2)}`);
      expect.soft(r.ratio, name).toBeGreaterThanOrEqual(4.5);
      if (name !== 'syn-punct') expect.soft(r.off, `${name} is painted`).toBeLessThan(NEAR); // the Rust block has no punctuation role
    }
    console.log(`code block contrast, ${pick.name}: ${seen.join(', ')}`);
    const dir = process.env.SHOTS_DIR;
    if (!dir) return;
    fs.mkdirSync(dir, { recursive: true });
    await page.mouse.move(0, 0);
    await chat(page, s.id).locator('.md').last().screenshot({ path: path.join(dir, `${pick.name.toLowerCase().replace(/ /g, '-')}-${test.info().project.name}.png`), animations: 'disabled' });
  });

filesTest('files_markdown_code_colours: a code block of a rendered Markdown file has them too', async ({ app, core }) => {
  await filesSetup(app, core, { extra: (dir) => fs.writeFileSync(path.join(dir, 'code.md'), `# Code\n\n${fence('ts', TSX)}\n`) });
  await openFile(app, 'code.md');
  const block = fileView(app, 'code.md').locator('.codeblk');
  await filesExpect.poll(async () => (await painted(block)).length, { timeout: 15_000 }).toBeGreaterThan(0);
});
