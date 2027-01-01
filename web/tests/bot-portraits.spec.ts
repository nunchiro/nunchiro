// Bot sidecar portraits: owner chunked upload (> 1 MiB) and bot portrait offer preview + approval.
// Both paths load portrait PNGs over the authenticated WebSocket as data:image/png;base64,... so
// they render cleanly under CSP img-src 'self' data: in the Tauri window and paired browsers.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import type { Locator, Page } from '@playwright/test';
import { type Core, expect, nunchiro, openWindow, test } from './fixtures';
import { execFileSync } from 'node:child_process';
import { mates, openSeat, repo, tokenClaude, tokenOf } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

/** Builds a valid uncompressed-entropy PNG larger than minBytes so chunked upload is exercised. */
function makeLargePng(width: number, height: number): Buffer {
  const crcTable = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    crcTable[n] = c >>> 0;
  }
  const crc32 = (buf: Buffer) => {
    let c = 0xffffffff;
    for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const t = Buffer.from(type, 'ascii');
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length, 0);
    const body = Buffer.concat([t, data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body), 0);
    return Buffer.concat([len, body, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  const stride = 1 + width * 3;
  const raw = Buffer.alloc(stride * height);
  let state = 0x9e3779b9;
  for (let y = 0; y < height; y++) {
    raw[y * stride] = 0;
    for (let i = 1; i < stride; i++) {
      state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
      raw[y * stride + i] = (state >>> 24) & 0xff;
    }
  }
  const idat = zlib.deflateSync(raw, { level: 0 });
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', idat),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

async function office(app: Page, core: Core) {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [
    { id: 'bot-dalsu', name: 'Dalsu', job: 'Splits goals into tasks, staffs and reviews them.', project, lead: true },
    { id: 'bot-ori', name: 'Ori', job: "Reviews every lead's work before it lands.", project },
  ]);
  await openWindow(app, {}, core);
  return { project };
}

async function openBots(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  await expect(app.locator('[data-bots]')).toBeVisible();
}

/** Where an element's text starts: its box edge plus its own padding, so a padded heading cannot pass as aligned. */
const textLeft = (el: Locator) =>
  el.evaluate((n) => n.getBoundingClientRect().left + parseFloat(getComputedStyle(n).paddingLeft));

async function expectRenderedDataPng(img: Locator) {
  await expect(img).toBeVisible();
  await expect
    .poll(async () =>
      img.evaluate((el) => {
        const i = el as HTMLImageElement;
        return {
          complete: i.complete,
          width: i.naturalWidth,
          height: i.naturalHeight,
          isDataPng: i.src.startsWith('data:image/png;base64,'),
        };
      }),
    )
    .toEqual({ complete: true, width: 256, height: 256, isDataPng: true });
}

for (const late of [true, false]) {
  test(`portrait after five seconds: ${late ? 'late reply' : 'one request per reconnect'}`, async ({ app, core }) => {
    let asked = 0;
    let connections = 0;
    let release = () => {};
    let disconnect = () => {};
    await app.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      connections++;
      disconnect = () => void ws.close();
      ws.onMessage((msg) => {
        const frame = typeof msg === 'string' ? JSON.parse(msg) : null;
        if (frame?.request?.op === 'bot_face_get') {
          asked++;
          if (late) {
            release = () => server.send(msg);
            return;
          }
          if (connections < 3) return ws.send(JSON.stringify({ id: frame.id, response: { Err: 'unavailable' } }));
        }
        server.send(msg);
      });
      server.onMessage((msg) => ws.send(msg));
    });
    await office(app, core);
    await openBots(app);
    await app.locator('[data-bots] [data-bot="bot-ori"]').click();
    const page = app.locator('[data-bot-page="bot-ori"]');
    await app.clock.install();
    await page.locator('input[type="file"]').setInputFiles({ name: 'face.png', mimeType: 'image/png', buffer: makeLargePng(256, 256) });
    await expect.poll(() => asked).toBe(late ? 1 : 3);
    await app.clock.runFor(5000);
    expect(asked).toBe(late ? 1 : 3);
    const img = page.locator('.bot-face-ctl .face img.f-img');
    await expect(img).toHaveCount(0);
    if (late) release();
    for (const next of late ? [] : [2, 3]) {
      disconnect();
      await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toHaveCount(0);
      await app.clock.runFor(1000);
      await expect.poll(() => connections).toBe(next);
      await expect.poll(() => asked).toBe(next + 2);
      await app.clock.runFor(2000);
      expect(asked).toBe(next + 2);
    }
    await expectRenderedDataPng(img);
  });
}

for (const recover of [true, false]) {
  test(`portrait retry: ${recover ? 'recovers' : 'stops after three requests'}`, async ({ app, core }, info) => {
    let asked = 0;
    await app.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      ws.onMessage((msg) => {
        const frame = typeof msg === 'string' ? JSON.parse(msg) : null;
        if (frame?.request?.op === 'bot_face_get') asked++;
        if (frame?.request?.op === 'bot_face_get' && (!recover || asked === 1)) {
          ws.send(JSON.stringify({ id: frame.id, response: { Err: 'unavailable' } }));
        } else server.send(msg);
      });
      server.onMessage((msg) => ws.send(msg));
    });
    await office(app, core);
    await openBots(app);
    await app.locator('[data-bots] [data-bot="bot-ori"]').click();
    const page = app.locator('[data-bot-page="bot-ori"]');
    if (!recover) await app.clock.install();
    await page.locator('input[type="file"]').setInputFiles({ name: 'face.png', mimeType: 'image/png', buffer: makeLargePng(256, 256) });
    const img = page.locator('.bot-face-ctl .face img.f-img');
    if (recover) {
      await expectRenderedDataPng(img);
      await app.screenshot({ path: `../.scratch/shots/face-${info.project.name}.png` });
    } else {
      await expect.poll(() => asked).toBe(3);
      await app.clock.runFor(5000);
      expect(asked).toBe(3);
      await expect(img).toHaveCount(0);
    }
  });
}

test('bot_portrait_upload_over_1mb_and_reset: chunked upload renders via data URI and >10 MiB is refused cleanly', async ({ app, core }) => {
  await office(app, core);
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'nunchiro-portrait-e2e-'));
  try {
    const bigPng = makeLargePng(700, 700);
    expect(bigPng.length, 'fixture PNG must exceed 1 MiB to exercise chunked upload').toBeGreaterThan(1024 * 1024);
    const pngPath = path.join(tmp, 'big.png');
    fs.writeFileSync(pngPath, bigPng);
    const teamJsonBefore = fs.readFileSync(path.join(core.home, 'team', 'team.json'), 'utf8');

    await openBots(app);
    await app.locator('[data-bots] [data-bot="bot-ori"]').click();
    const page = app.locator('[data-bot-page="bot-ori"]');
    await expect(page).toBeVisible();

    await page.locator('input[type="file"]').setInputFiles(pngPath);
    const img = page.locator('.bot-face-ctl .face img.f-img');
    await expectRenderedDataPng(img);
    await expect(page.locator('[data-bot-face-reset]')).toBeVisible();

    // Sidecar files exist on disk while team.json/bots.json stay completely untouched.
    expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'face.png'))).toBe(true);
    expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'face.json'))).toBe(true);
    expect(fs.readFileSync(path.join(core.home, 'team', 'team.json'), 'utf8')).toBe(teamJsonBefore);
    expect(fs.existsSync(path.join(core.home, 'team', 'bots.json'))).toBe(false);

    // Oversize (> 10 MiB) file is refused client-side cleanly without dropping the WebSocket or losing the portrait.
    const overPath = path.join(tmp, 'too-big.png');
    const overBuf = Buffer.alloc(10 * 1024 * 1024 + 64);
    bigPng.subarray(0, 8).copy(overBuf, 0);
    fs.writeFileSync(overPath, overBuf);
    await page.locator('input[type="file"]').setInputFiles(overPath);
    await expect(page.locator('.bot-face-ctl [role="alert"]')).toContainText('10 MiB');
    await expectRenderedDataPng(img);

    // Reset removes the sidecar and restores the geometric SVG face.
    await page.locator('[data-bot-face-reset]').click();
    await expect(img).toHaveCount(0);
    await expect(page.locator('.bot-face-ctl .face svg')).toBeVisible();
    expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'face.png'))).toBe(false);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('bot_portrait_offer_card: preview renders via WS data URI and Use portrait commits it', async ({ app, core }) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'nunchiro-offer-e2e-'));
  try {
    // Seat Ori in a real project directory outside core.home so workspace confinement holds end-to-end.
    const rawProject = path.join(tmp, 'project');
    fs.mkdirSync(rawProject, { recursive: true });
    const project = fs.realpathSync(rawProject);
    execFileSync('git', ['-C', project, 'init', '-q', '-b', 'main']);
    execFileSync('git', ['-C', project, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-q', '--allow-empty', '-m', 'init']);
    tokenClaude(core);
    mates(core, [
      { id: 'bot-dalsu', name: 'Dalsu', job: 'Splits goals into tasks, staffs and reviews them.', project, lead: true },
      { id: 'bot-ori', name: 'Ori', job: "Reviews every lead's work before it lands.", project },
    ]);
    await openWindow(app, {}, core);

    const bigPng = makeLargePng(700, 700);
    expect(bigPng.length).toBeGreaterThan(1024 * 1024);
    const outsidePath = path.join(tmp, 'outside.png');
    fs.writeFileSync(outsidePath, bigPng);
    const homePath = path.join(core.home, 'inside-home.png');
    fs.writeFileSync(homePath, bigPng);
    const pngPath = path.join(project, 'proposal.png');
    fs.writeFileSync(pngPath, bigPng);

    const ori = await openSeat(app, core, 'Ori');
    const token = await tokenOf(core, ori);
    expect(() => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, ['bot', 'face', 'propose', outsidePath])).toThrow(
      /portrait file could not be read/,
    );
    expect(() => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, ['bot', 'face', 'propose', homePath])).toThrow(
      /portrait file could not be read/,
    );
    const out = nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, ['bot', 'face', 'propose', pngPath]);
    expect(out).toContain('The owner is asked on a card');

    // Nothing committed before owner approval.
    expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'face.png'))).toBe(false);

    const icon = app.locator('#icon-decisions');
    await expect(icon.locator('.wdot')).toBeVisible();
    await icon.click();

    const card = app.locator('.dw [data-face-offer="bot-ori"]');
    await expect(card).toBeVisible();
    const previewImg = card.locator('.face-offer-body .face img.f-img');
    await expectRenderedDataPng(previewImg);

    await card.locator('[data-act="use-portrait"]').click();
    await expect(card).toHaveCount(0);
    await expect.poll(() => fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'face.png'))).toBe(true);

    // Committed portrait renders on Ori's bot page via WS data URI.
    await openBots(app);
    await app.locator('[data-bots] [data-bot="bot-ori"]').click();
    const page = app.locator('[data-bot-page="bot-ori"]');
    await expectRenderedDataPng(page.locator('.bot-face-ctl .face img.f-img'));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('bot_portrait_studio_and_gallery_s01: gallery shows S01 avatars, studio supports agent choice, drag-and-drop, and S01 preset commit', async ({ app, core }) => {
  const prompts: { id: string; text: string }[] = [];
  app.on('websocket', (ws) => {
    ws.on('framesent', ({ payload }) => {
      try {
        const msg = JSON.parse(String(payload)) as { request?: { op?: string; id?: string; text?: string } };
        if (msg.request?.op === 'agent_prompt' && msg.request.id && msg.request.text) {
          prompts.push({ id: msg.request.id, text: msg.request.text });
        }
      } catch {}
    });
  });
  await app.setViewportSize({ width: 1440, height: 900 });
  await office(app, core);
  await openBots(app);

  // Gallery cards display bundled S01 pixel-art avatars for shipped templates.
  await app.locator('[data-bots-templates]').click();
  const gallery = app.locator('[data-templates-gallery]');
  await expect(gallery).toBeVisible();
  const galleryAvatar = gallery.locator('[data-template-card="bot-designer"] img.tpl-card-avatar');
  await expect(galleryAvatar).toBeVisible();
  await expect
    .poll(() =>
      galleryAvatar.evaluate((el) => {
        const i = el as HTMLImageElement;
        return { complete: i.complete, width: i.naturalWidth, height: i.naturalHeight };
      }),
    )
    .toEqual({ complete: true, width: 256, height: 256 });

  // The dialog pads once: its title, lines and lists share one left edge, and the place select draws one chevron.
  const padding = await gallery.evaluate((el) => [getComputedStyle(el).paddingLeft, getComputedStyle(el).paddingRight].map(parseFloat));
  expect(Math.min(...padding)).toBeGreaterThanOrEqual(16);
  const aligned = async (title: string, others: string[]) => {
    const left = await textLeft(gallery.locator(title));
    for (const other of others) {
      expect(Math.abs((await textLeft(gallery.locator(other))) - left), other).toBeLessThanOrEqual(2);
    }
  };
  await aligned('.tpl-head h2', ['.tpl-subtitle']);
  await gallery.locator('[data-template-pick="bot-designer"]').click();
  await aligned('.tpl-sheet-title h2', ['.tpl-desc', '.nb-foot']);
  await expect(gallery.locator('.ssel select')).toHaveCSS('appearance', 'none');
  await gallery.locator('[data-template-back]').click();
  await gallery.locator('.tpl-head .nb-btn').click();
  await expect(gallery).toHaveCount(0);

  // Open Ori's bot page and launch Portrait Studio.
  await app.locator('[data-bots] [data-bot="bot-ori"]').click();
  const page = app.locator('[data-bot-page="bot-ori"]');
  await expect(page).toBeVisible();
  await page.locator('[data-bot-face-create]').click();
  const studio = page.locator('[data-bot-face-studio]');
  await expect(studio).toBeVisible();
  const presets = studio.locator('.face-preset-grid .face-preset-btn');
  await expect(presets).toHaveCount(31);
  const sources = await presets.locator('img').evaluateAll((imgs) => imgs.map((img) => img.getAttribute('src')));
  expect(new Set(sources).size).toBe(31);
  // At desktop width the original nine still fit across, with the extra presets wrapping below.
  const tops = await presets.evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().top)));
  expect(new Set(tops.slice(0, 9)).size).toBe(1);
  expect(tops[30]).toBeGreaterThan(tops[0]);

  // User explicitly chooses a connected agent; prompt reflects Sunlit PixelBot style + team anti-duplicate roster.
  await expect(studio.locator('[data-face-agent-opt="claude"]')).toBeVisible();
  await studio.locator('[data-face-agent-opt="claude"]').click();
  await expect(studio.locator('[data-face-agent-opt="claude"]')).toHaveAttribute('aria-checked', 'true');
  await expect(studio.locator('[data-face-start-agent]')).toContainText('Claude Code');
  await studio.locator('.face-prompt-fold summary').click();
  const promptText = await studio.locator('[data-face-prompt-text]').textContent();
  expect(promptText).toContain('Ori');
  expect(promptText).toContain('Dalsu');
  expect(promptText).toContain('Sunlit PixelBot');
  expect(promptText).not.toContain('Ghibli');
  expect(promptText).toContain('32x32');
  expect(promptText).toContain('nunchiro bot face propose');
  await expect(studio.locator('[data-face-finder-pick]')).toBeVisible();

  // Drag-and-drop PNG onto the dropzone commits a 256x256 portrait sidecar.
  const dropPng = makeLargePng(64, 64);
  const b64 = dropPng.toString('base64');
  await studio.locator('[data-bot-face-dropzone]').evaluate((el, encoded) => {
    const raw = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
    const file = new File([raw], 'dropped.png', { type: 'image/png' });
    const dt = new DataTransfer();
    dt.items.add(file);
    el.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt }));
    el.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt }));
  }, b64);
  const img = page.locator('.bot-face-ctl .face img.f-img');
  await expectRenderedDataPng(img);
  expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'face.png'))).toBe(true);

  // Reset face, then apply a bundled S01 preset with 1 click.
  await page.locator('[data-bot-face-reset]').click();
  await expect(img).toHaveCount(0);
  await studio.locator('[data-s01-preset="bot-designer"]').click();
  await expectRenderedDataPng(img);
  expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'face.png'))).toBe(true);

  // Clicking "Create with Claude Code" starts a session, queues the portrait prompt via agent_prompt, and opens it cleanly.
  const beforeIds = new Set((core.cli('session', 'list') as { sessions: { id: string }[] }).sessions.map((s) => s.id));
  await studio.locator('[data-face-start-agent]').click();
  await expect(studio).toHaveCount(0);
  let startedId = '';
  await expect
    .poll(() => {
      const sessions = (core.cli('session', 'list') as { sessions: { id: string; kind: string }[] }).sessions;
      const added = sessions.find((s) => !beforeIds.has(s.id) && s.kind === 'claude');
      startedId = added?.id ?? '';
      return startedId;
    })
    .not.toBe('');
  await expect
    .poll(() => prompts.find((p) => p.id === startedId)?.text ?? '')
    .toContain('Sunlit PixelBot');
  expect(prompts.find((p) => p.id === startedId)?.text).toContain('nunchiro bot face propose');
});

test('non_lead_project_bot_shows_portrait_in_sidebar_without_lead_attributes', async ({ app, core }) => {
  await office(app, core);
  const oriId = await openSeat(app, core, 'Ori');
  const row = app.locator(`.tree button.row.wt2[data-menu-session="${oriId}"]`);
  await expect(row).toBeVisible();
  await expect(row.locator('.lface .face')).toHaveCount(1);
  await expect(row.locator('.pm')).toHaveCount(0);
  await expect(row).not.toHaveAttribute('data-lead', '');
});
