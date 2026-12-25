// Small layout, wording and colour defects of the sidebar, the session header, the chat and the needs-you tray, each
// measured in the rendered window. Chromium and WebKit.
import fs from 'node:fs';
import path from 'node:path';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import type { Locator, Page } from '@playwright/test';
import { STONE_LIGHT_PICK, WARM_CHARCOAL_PICK } from '../src/themes/claude-studio';
import { rowState } from '../src/tree';
import { WtRow } from '../src/tree/RowIcon';
import type { Session } from '../src/types';
import { readyLine } from '../src/chat/readyLine';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { lowContrast } from './contrast-scan';
import { type Core, stripAbove } from './fixtures';
import { append, type ChatCore, expect, rec, test } from './fixtures/chat/harness';
import { makeT } from './i18n-tables';
import { mates } from './leader-990';

const LANGS = ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt'] as const;
type Lang = (typeof LANGS)[number];
const THEMES = { dark: WARM_CHARCOAL_PICK, light: STONE_LIGHT_PICK };
const PR = 'https://github.com/example/app/pull/41';
const LONG_KO = '리뷰어 · 보안 커널 2차 검토와 권한 경계 재확인 fix/사이드바-간격';

type Counts = { running: number; needs_you: number; failed: number };
type Patch = { state?: 'idle' | 'work' | 'need'; minutes?: number; ready?: Counts; more?: Record<string, unknown> };

/** Passes the window socket through and edits the sessions of each snapshot by their label. */
async function wire(page: Page) {
  const replays = new Map<object, () => void>();
  const w = { patches: {} as Record<string, Patch>, again: () => replays.forEach((go) => go()) };
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m !== 'string' || (JSON.parse(m) as { event?: string }).event !== 'snapshot') return ws.send(m);
      const send = () => {
        const f = JSON.parse(m) as { sessions: (Session & Record<string, unknown>)[] };
        for (const s of f.sessions) {
          const p = w.patches[s.label ?? ''];
          if (!p) continue;
          const at = Date.now() - (p.minutes ?? 3) * 60_000;
          const state = p.state ?? 'idle';
          Object.assign(s.attention, { working: state === 'work', waiting: state === 'need', failed: false, stale: false, input_blocked: false, last_activity: at, working_since: state === 'work' ? at : 0, waiting_for_children: p.ready ? true : undefined });
          if (state === 'need') Object.assign(s, { pending: [{ id: `d-${s.id}`, session_id: s.id, scope: 'x', kind: 'permission', text: 'Run pnpm test in web/?', choices: [], sources: ['hook'], observed_at: at, actionable: true, reconciled: false, screen_text: 'Run pnpm test in web/?' }] });
          if (p.ready) Object.assign(s, { children: p.ready, by_machine: { 'This Mac': p.ready } });
          Object.assign(s, p.more);
        }
        ws.send(JSON.stringify(f));
      };
      replays.set(ws, send);
      send();
    });
    ws.onClose(() => replays.delete(ws));
  });
  return w;
}

/** Opens the window in one language and theme, on a session's tab. */
async function open(page: Page, id: string, { lang = 'en' as Lang, theme = 'dark' as keyof typeof THEMES, width = 1280 } = {}) {
  await page.addInitScript(
    ([pick, language]) => {
      const was = JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}') as object;
      localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ ...was, themeMode: 'fixed', themeFixed: pick, language }));
      localStorage.setItem('nunchiro.firstrun.started', '1');
      localStorage.setItem('nunchiro.layout.strip-left-chat.v1', '1');
    },
    [THEMES[theme], lang] as const,
  );
  await page.setViewportSize({ width, height: 800 });
  await page.goto('/');
  await page.locator(`.tab[data-tab="${id}"]`).click({ timeout: 20_000 });
}

function startAcp(core: Core, name = 'talker', project = 'nunchiro') {
  const cmd = fakeAcp(core, name, `${name} 1.0`, ['modes:request-review,accept-edits,plan']);
  fs.writeFileSync(agentsToml(core), tomlEntry(name, cmd));
  const hash = ownerOk(core, { op: 'acp_agent_status', name }).view.hash as string;
  ownerOk(core, { op: 'acp_agent_grant', name, hash });
  return ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project(project), args: [name], model: null, effort: null, resume: null } }).session.id as string;
}

const box = (l: Locator) => l.evaluate((e) => e.getBoundingClientRect().toJSON() as DOMRect);
const over = (l: Locator) => l.evaluate((e) => e.scrollWidth - e.clientWidth);

/** The width of `el` that its scrolling or clipping parents really draw. */
const drawn = (l: Locator) =>
  l.evaluate((el) => {
    const r = el.getBoundingClientRect();
    let [left, right] = [r.left, r.right];
    for (let p = el.parentElement; p; p = p.parentElement)
      if (getComputedStyle(p).overflowX !== 'visible') {
        const b = p.getBoundingClientRect();
        [left, right] = [Math.max(left, b.left), Math.min(right, b.right)];
      }
    return { drawn: Math.max(0, right - left), full: r.width };
  });

// ---------- the sidebar

test('tree_row_prefix_dot_has_even_space_on_both_sides', async ({ page, chatCore }) => {
  const project = chatCore.project('nunchiro');
  const shell = chatCore.shell(project, 'same'); // two agents with one name: the rows say which agent each is
  chatCore.cli('session', 'start', '--kind', 'claude', '--project', project, '--label', 'same');
  const w = await wire(page);
  w.patches = { same: { more: { teammate: 'bot' } } }; // bots' seats: an ordinary session has no row
  await open(page, shell.id);
  await expect(page.locator('.tree .row.wt2 .pre').first()).toBeVisible();
  const gaps = await page.locator('.tree .row.wt2 .pre').evaluateAll((els) =>
    els.map((pre) => {
      const words = pre.firstChild as Text;
      const tail = pre.lastChild as Text;
      const at = tail.data.lastIndexOf('·');
      const rect = (node: Node, from?: number) => {
        const r = document.createRange();
        if (from === undefined) r.selectNodeContents(node);
        else (r.setStart(node, from), r.setEnd(node, from + 1));
        return r.getBoundingClientRect();
      };
      const dot = rect(tail, at);
      return { left: dot.left - rect(words).right, right: rect(pre.nextElementSibling!).left - dot.right };
    }),
  );
  expect(gaps.length).toBeGreaterThan(0);
  for (const g of gaps) expect(Math.abs(g.left - g.right), JSON.stringify(g)).toBeLessThanOrEqual(2);
});

test('tree_row_hover_menu_never_covers_the_time', async ({ page, chatCore }) => {
  const project = chatCore.project('nunchiro');
  const long = chatCore.wtShell(project, LONG_KO);
  const short = chatCore.wtShell(project, 'web');
  const w = await wire(page);
  w.patches = { [LONG_KO]: { minutes: 102 }, web: { minutes: 4 } };
  await open(page, long.id);
  for (const id of [long.id, short.id]) {
    const row = page.locator(`.tree .row.wt2[data-menu-session="${id}"]`);
    await row.hover();
    const more = row.locator('xpath=..').locator('.wtmore');
    await expect(more).toHaveCSS('opacity', '1');
    const found = await row.locator('.rslot-t').evaluate((time) => {
      const a = time.getBoundingClientRect();
      const b = time.closest('.wtwrap')!.querySelector('.wtmore')!.getBoundingClientRect();
      return { time: time.textContent, shown: getComputedStyle(time).opacity !== '0', overlap: Math.round(Math.min(a.right, b.right) - Math.max(a.left, b.left)) };
    });
    expect(found.time).not.toBe('');
    expect(found.shown && found.overlap > 0, JSON.stringify(found)).toBe(false);
  }
});

test.describe('touch', () => {
  test.use({ hasTouch: true, isMobile: true });
  test('tree_row_time_stays_clear_of_the_menu_on_touch', async ({ page, chatCore }) => {
    const s = chatCore.wtShell(chatCore.project('nunchiro'), 'web');
    const w = await wire(page);
    w.patches = { web: { minutes: 102 } };
    await open(page, s.id);
    expect(await page.evaluate(() => matchMedia('(hover: none)').matches)).toBe(true);
    const row = page.locator(`.tree .row.wt2[data-menu-session="${s.id}"]`);
    await expect(row.locator('.rslot-t')).toHaveText('1h 42m');
    await expect(row.locator('xpath=..').locator('.wtmore')).toBeVisible(); // it comes with the worktree list, and the time steps aside for it
    const [time, more] = [await box(row.locator('.rslot-t')), await box(row.locator('xpath=..').locator('.wtmore'))];
    expect(time.right, `${time.left}..${time.right} and ${more.left}..${more.right}`).toBeLessThanOrEqual(more.left + 1);
  });
});

test('tree_row_role_tag_is_whole_or_gone', async ({ page }) => {
  const css = ['tokens.css', 'styles.css', 'layout.css', 'keys.css', 'chrome.css', 'tree/tree.css', 'tree/rowmark.css', 'tree/tp2.css', 'lead/lead.css'].map((f) => fs.readFileSync(path.join(import.meta.dirname, '../src', f), 'utf8')).join('\n');
  const t = makeT('ko', 'ko');
  const now = Date.now();
  const row = (name: string) => {
    const s = { id: 's', kind: 'claude', project: '/p', cwd: '/p', label: name, state: 'running', level: 'standard', model: 'sonnet', effort: 'medium', pending: [], attention: { working: false, waiting: false, stale: false, failed: false, last_activity: now - 18 * 60_000 } } as unknown as Session;
    const state = rowState({ path: 'main:s', name, sessions: [s] } as never, [s], undefined, now, undefined, t);
    return renderToStaticMarkup(createElement('span', { className: 'wtwrap' }, createElement(WtRow, { name, tag: t('bots.seat.chief'), state, sessionId: s.id, seat: s, sessions: [s], t })));
  };
  await page.setContent(`<style>${css}</style><aside class="dock l"><nav class="tree">${row('비서')}${row('비서실장 Chief')}${row('비서실장 Chief — 아침 브리핑과 일정 정리')}</nav></aside>`);
  const seen = { whole: 0, gone: 0 };
  for (let width = 208; width <= 420; width += 4) {
    await page.locator('.dock').evaluate((e, w) => ((e as HTMLElement).style.width = `${w}px`), width);
    const tags = await page.locator('.row.wt2').evaluateAll((rows) =>
      rows.map((r) => {
        const tag = r.querySelector('.lead-tag')!;
        const text = document.createRange();
        text.selectNodeContents(tag);
        const [a, b, c] = [text.getBoundingClientRect(), tag.getBoundingClientRect(), r.querySelector('.n')!.getBoundingClientRect()];
        // What is left of the words inside the tag's own box and the row's name area.
        const x = Math.min(a.right, b.right, c.right) - Math.max(a.left, b.left);
        const y = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
        const clips = getComputedStyle(tag).overflow !== 'visible';
        return { full: a.width, drawn: clips && y < a.height / 2 ? 0 : Math.max(0, x) };
      }),
    );
    for (const tag of tags) {
      if (tag.drawn >= tag.full - 0.5 && tag.full > 0) seen.whole++;
      else (expect(tag.drawn, `tag cut at ${width}px: ${JSON.stringify(tag)}`).toBeLessThanOrEqual(0.5), seen.gone++);
    }
  }
  expect(seen.whole).toBeGreaterThan(0);
  expect(seen.gone).toBeGreaterThan(0);
});

// The component's own rules must not beat the narrow sidebar's rule that drops the role words: the built window, so the
// real stylesheet order decides.
test('tree_row_role_tag_takes_no_room_in_the_narrowest_sidebar', async ({ page, chatCore }) => {
  mates(chatCore, [{ id: 'mate-chief', name: 'Chief of staff', lead: true }]);
  const s = chatCore.chat('web');
  await open(page, s.id);
  const tag = page.locator('.tree .home-mate[data-mate="mate-chief"] .lead-tag');
  await expect(tag).toBeVisible();
  await page.locator('.dock.l').evaluate((e) => ((e as HTMLElement).style.width = '208px'));
  await expect.poll(async () => (await box(page.locator('.tree'))).width).toBeLessThanOrEqual(211);
  await expect(tag).toHaveCSS('display', 'none');
});

// ---------- the session header

/** A chat in the Korean window with a long name whose PR question still waits for its answer. */
async function prOffer(page: Page, core: ChatCore) {
  const s = core.chat(LONG_KO, true, false, 'nunchiro-데스크톱-앱-리디자인-workspace');
  append(s.file, rec.user('PR 열어줘'), rec.use('t1', 'Bash', { command: 'gh pr create' }), rec.result('t1', PR));
  await open(page, s.id, { lang: 'ko' });
  await expect(page.locator('.shead .prchip .offer')).toBeVisible({ timeout: 20_000 });
  return s;
}

test('header_pr_offer_answers_stay_whole_at_1280_in_korean', async ({ page, chatCore }) => {
  await prOffer(page, chatCore);
  await page.keyboard.press('Meta+K');
  const palette = page.locator('.palette input');
  await palette.fill('인스펙터 열기');
  await expect(page.locator('.palette [role="option"]').first()).toContainText('인스펙터 열기');
  await palette.press('Enter');
  await expect(page.locator('.insp').first()).toBeVisible();
  const answers = page.locator('.shead .prchip .offer .btn');
  await expect(answers).toHaveCount(2);
  for (const i of [0, 1]) {
    const a = await drawn(answers.nth(i));
    expect(a.full - a.drawn, `answer ${i}: ${JSON.stringify(a)}`).toBeLessThanOrEqual(0.5);
  }
  expect(await over(page.locator('.shead'))).toBeLessThanOrEqual(0);
  expect((await box(page.locator('.shead > b'))).width, 'the name still reads').toBeGreaterThan(60);
});

test('header_fits_the_narrowest_chat_column', async ({ page, chatCore }) => {
  const plain = chatCore.chat(`${LONG_KO} 2`, true, false, 'nunchiro-데스크톱-앱-리디자인-workspace');
  const s = await prOffer(page, chatCore);
  await page.addInitScript(() => localStorage.setItem('nunchiro.pane.width.v2', JSON.stringify({ terminal: 900 })));
  await page.reload();
  await page.locator(`.tab[data-tab="${s.id}"]`).click({ timeout: 20_000 });
  await page.locator('nav[data-bar="right"] button.ai[aria-label^="터미널"]').click();
  await expect(page.locator('[data-side-pane]:not([hidden])')).toBeVisible();
  await expect.poll(async () => Math.round((await box(page.locator('.shead'))).width)).toBeLessThanOrEqual(330);
  await expect(page.locator('.shead .prchip .offer')).toBeAttached({ timeout: 20_000 });
  expect(await over(page.locator('.shead'))).toBeLessThanOrEqual(0);
  const state = await drawn(page.locator('.shead .prchip > :first-child'));
  expect(state.full - state.drawn, 'the PR state stays whole').toBeLessThanOrEqual(0.5);
  const end = await box(page.locator('.shead .hmore'));
  expect(end.right).toBeLessThanOrEqual((await box(page.locator('.shead'))).right);
  // The same without a pull request.
  await page.locator(`.tab[data-tab="${plain.id}"]`).evaluate((e) => (e as HTMLElement).click());
  await expect(page.locator('.shead > b')).toHaveText(`${LONG_KO} 2`);
  await expect(page.locator('.shead .prchip')).toHaveCount(0);
  expect(await over(page.locator('.shead'))).toBeLessThanOrEqual(0);
});

test('header_says_the_state_first_and_names_the_acp_agent', async ({ page, chatCore }) => {
  const id = startAcp(chatCore);
  await open(page, id);
  const details = page.locator('.shead > .dim').first();
  await expect(details).toHaveText(/^Idle · nunchiro · talker \(ACP\)$/i);
  await expect(details).toHaveAttribute('data-tip', /^Idle · nunchiro · talker \(ACP\)$/i);
});

// ---------- the chat

const COUNTS: Counts = { running: 3, needs_you: 1, failed: 1 };

test('ready_bar_shows_it_opens_something_and_marks_who_waits', async ({ page, chatCore }) => {
  const s = chatCore.chat('lead');
  append(s.file, rec.user('go'), rec.assistant('Started.'), rec.end());
  const w = await wire(page);
  w.patches = { lead: { ready: COUNTS } };
  await open(page, s.id);
  await expect(page.locator('.composer textarea').first(), 'a wide composer keeps its height').toHaveCSS('min-height', '46px');
  const bar = page.locator('button.wline.ready');
  await expect(bar).toHaveText(readyLine(makeT('en', 'en'), { children: COUNTS }, false));
  await expect(bar.locator('.ready-go')).toBeVisible();
  const need = bar.locator('.ready-need');
  await expect(need).toHaveText('1 needs you');
  const colours = await need.evaluate((e) => [getComputedStyle(e).color, getComputedStyle(e.parentElement!).color]);
  expect(colours[0]).not.toBe(colours[1]);
  expect((await page.evaluate(lowContrast)).filter((l) => l.includes('needs you'))).toEqual([]);
});

test('held_message_reads_notice_then_words_with_its_icons_beside_them', async ({ page, chatCore }) => {
  const s = chatCore.chat('held', false);
  const w = await wire(page);
  const words = 'First fix the row height in web/src/tree/tp2.css, then compare both themes, and wait for me before the merge.';
  w.patches = { held: { state: 'work', more: { send_log: [{ id: 'h1', sender: 'user', at: 1, content: words, keys: [], submit: true, status: 'queued' }], send_waits: { h1: 'stop_slow' } } } };
  await open(page, s.id);
  const row = page.locator('.composer .queued.held');
  await expect(row).toContainText(words);
  const [notice, text, icons, input] = await Promise.all([box(row.locator('b')), box(row.locator('.queued-text')), box(row.locator('.wacts')), page.locator('.composer textarea').first().evaluate((e) => e.getBoundingClientRect().left + parseFloat(getComputedStyle(e).paddingLeft))]);
  expect(text.top, 'the words start under the notice').toBeGreaterThanOrEqual(notice.bottom - 0.5);
  expect(icons.left, 'Edit and Delete are beside the words, not after them').toBeGreaterThanOrEqual(text.right - 0.5);
  await expect(row.locator('.wbtn')).toHaveCount(2);
  for (const icon of await row.locator('.wbtn').all()) expect((await box(icon)).height).toBeGreaterThanOrEqual(24);
  expect(Math.abs(notice.left - input), 'the row starts where the typed text starts').toBeLessThanOrEqual(1);
});

/** Opens the read-only Side chat of an ACP session. */
async function sideChat(page: Page, core: Core, lang: Lang = 'en', project = 'nunchiro') {
  const id = startAcp(core, 'talker', project);
  await open(page, id, { lang, width: 1024 });
  await page.locator('.shead .hbtn').filter({ hasText: makeT(lang, lang)('chat.side.title') }).click();
  await expect(page.locator('[data-side-chat]')).toBeVisible();
  return id;
}

test('read_only_chip_is_calm_text_not_a_faded_control', async ({ page, chatCore }) => {
  await sideChat(page, chatCore);
  const chip = page.locator('button.ch.perm', { hasText: 'Read-only' });
  await expect(chip).toBeVisible();
  await expect(chip).toBeDisabled();
  await expect(chip).toHaveCSS('opacity', '1');
  expect(await chip.evaluate((e) => {
    const probe = e.parentElement!.appendChild(document.createElement('i'));
    probe.style.color = 'var(--muted)';
    const same = getComputedStyle(probe).color === getComputedStyle(e).color;
    probe.remove();
    return same;
  })).toBe(true);
});

test('side_chat_placeholder_shows_every_line_in_every_language', async ({ page, chatCore }) => {
  await sideChat(page, chatCore);
  const input = page.locator('.cbox', { has: page.locator('button.ch.perm[disabled]') }).locator('textarea');
  await expect(input).toBeVisible();
  const cut: Record<string, unknown>[] = [];
  for (const lang of LANGS) {
    const found = await input.evaluate((e, words) => {
      const box = e as HTMLTextAreaElement;
      box.placeholder = words;
      const s = getComputedStyle(box);
      const copy = document.body.appendChild(document.createElement('div'));
      Object.assign(copy.style, { position: 'absolute', visibility: 'hidden', boxSizing: 'border-box', width: `${box.clientWidth}px`, font: s.font, letterSpacing: s.letterSpacing, padding: s.padding, whiteSpace: 'pre-wrap', overflowWrap: 'break-word' });
      copy.textContent = words;
      const need = copy.getBoundingClientRect().height;
      copy.remove();
      return { need: Math.round(need), has: box.clientHeight, width: box.clientWidth };
    }, makeT(lang, lang)('composer.placeholder'));
    if (found.need > found.has + 1) cut.push({ lang, ...found });
  }
  expect(cut).toEqual([]);
});

for (const [lang, width] of [['ko', 1024], ['ko', 1280], ['en', 1024]] as const)
  test(`empty_chat_headline_breaks_only_between_words_${lang}_${width}`, async ({ page, chatCore }) => {
    const project = lang === 'ko' ? 'nunchiro-데스크톱-앱-리디자인-workspace' : 'customer_dashboard_redesign';
    await sideChat(page, chatCore, lang, project);
    await page.setViewportSize({ width, height: 800 });
    const heads = page.locator('.cscroll > .empty h3');
    await expect(heads).toHaveCount(2); // the main chat's and the Side chat's
    const inside = await heads.evaluateAll((els) =>
      els.flatMap((h) => {
        const walk = document.createTreeWalker(h, NodeFilter.SHOW_TEXT);
        const chars: { c: string; top: number }[] = [];
        for (let n = walk.nextNode() as Text | null; n; n = walk.nextNode() as Text | null)
          for (let i = 0; i < n.data.length; i++) {
            const r = document.createRange();
            (r.setStart(n, i), r.setEnd(n, i + 1));
            chars.push({ c: n.data[i], top: r.getBoundingClientRect().top });
          }
        const ink = chars.filter((x, i) => x.c.trim() || chars[i - 1]?.c.trim());
        return ink.flatMap((x, i) => (i && x.c.trim() && x.top > ink[i - 1].top + 4 && !/[\s_-]/.test(ink[i - 1].c) ? [`${ink.slice(Math.max(0, i - 8), i).map((y) => y.c).join('')} / ${ink.slice(i, i + 6).map((y) => y.c).join('')}`] : []));
      }),
    );
    expect(inside).toEqual([]);
    for (const i of [0, 1]) expect(await over(heads.nth(i))).toBeLessThanOrEqual(0);
  });

test('chat_rules_use_colours_that_exist', async ({ page, chatCore }) => {
  const s = chatCore.chat('colours');
  await open(page, s.id);
  await expect(page.locator(`.chat[data-session="${s.id}"]`)).toBeVisible();
  const found = await page.evaluate(() => {
    const host = document.querySelector('.chat')!.appendChild(document.createElement('div'));
    host.innerHTML = '<p class="remote-pty-fallback">x</p><span class="steer-tag">x</span><div class="chcard"><button class="more">x</button></div><div class="msg wake">x</div><i id="line" style="color:var(--line)"></i><i id="muted" style="color:var(--muted)"></i>';
    const css = (sel: string) => getComputedStyle(host.querySelector(sel)!);
    const rule = css('.remote-pty-fallback');
    const out = {
      rule: `${rule.borderBottomWidth} ${rule.borderBottomStyle} ${rule.borderBottomColor}`,
      line: `1px solid ${css('#line').color}`,
      words: ['.steer-tag', '.chcard .more', '.msg.wake'].map((sel) => css(sel).color),
      muted: css('#muted').color,
      body: getComputedStyle(host).color,
    };
    host.remove();
    return out;
  });
  expect(found.rule).toBe(found.line);
  expect(found.muted).not.toBe(found.body);
  expect(found.words).toEqual([found.muted, found.muted, found.muted]);
});

// ---------- the needs-you tray

async function tray(page: Page, core: ChatCore, opts: Parameters<typeof open>[2]) {
  stripAbove(core);
  const s = core.chat('docs', true, false, 'nunchiro');
  append(s.file, rec.user('Tidy the guide.'), rec.assistant('Done.'), rec.end());
  const peer = core.chat('lead', true, false, 'nunchiro');
  core.chat(LONG_KO, true, false, 'nunchiro');
  core.chat('second', true, false, 'nunchiro');
  const w = await wire(page);
  w.patches = { [LONG_KO]: { state: 'need' }, second: { state: 'need' } };
  await page.addInitScript(([a, b]) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [a]: [{ id: 'sp-x', side: 'right', what: `session:${b}` }] })), [s.id, peer.id]);
  await open(page, s.id, opts);
  await expect(page.locator('.qstrip .qcard').first()).toBeAttached();
  return s;
}

for (const theme of ['dark', 'light'] as const)
  test(`tray_key_hint_is_readable_${theme}`, async ({ page, chatCore }) => {
    await tray(page, chatCore, { theme });
    const hint = page.locator('.qstrip .sh .kbd');
    await expect(hint).toBeVisible();
    const words = (await hint.textContent())!;
    expect((await page.evaluate(lowContrast)).filter((l) => l.includes('.kbd') && l.endsWith(words))).toEqual([]);
  });

test('tray_card_keeps_its_name_and_button_in_a_narrow_split', async ({ page, chatCore }) => {
  for (const lang of ['ko', 'en'] as const) {
    if (lang === 'ko') await tray(page, chatCore, { lang, width: 1024 });
    else {
      await page.addInitScript(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ language: 'en' })));
      await page.reload();
      await expect(page.locator('.qstrip .qcard').first()).toBeAttached({ timeout: 20_000 });
    }
    const card = page.locator('.qstrip .qcard').first();
    for (const part of ['.tg', '.who', '.qopen']) {
      const p = await drawn(card.locator(part));
      expect(p.full - p.drawn, `${lang} ${part} ${JSON.stringify(p)}`).toBeLessThanOrEqual(0.5);
      expect(p.drawn, `${lang} ${part}`).toBeGreaterThan(20);
    }
    // The line stays one line: nothing in the tray is taller than it.
    const strip = await box(page.locator('.qstrip'));
    for (const b of await page.locator('.qstrip .sh > :not(.sr)').evaluateAll((els) => els.map((e) => e.getBoundingClientRect().toJSON() as DOMRect)))
      expect(b.height).toBeLessThanOrEqual(strip.height);
    expect(await over(page.locator('.qstrip'))).toBeLessThanOrEqual(0);
  }
});

test('chat_stays_at_the_bottom_when_only_its_width_shrinks', async ({ page, chatCore }) => {
  const s = chatCore.chat('lead');
  for (let i = 0; i < 40; i++) append(s.file, rec.user(`go ${i}`), rec.assistant('Ok.'), rec.end());
  const w = await wire(page);
  w.patches = { lead: { ready: COUNTS } };
  await open(page, s.id);
  const list = page.locator(`.chat[data-session="${s.id}"] .cscroll`);
  const strip = list.locator('button.wline.ready');
  await expect(strip).toBeVisible();
  const gap = () => list.evaluate((e) => e.scrollHeight - e.clientHeight - e.scrollTop);
  await expect.poll(gap).toBeLessThanOrEqual(2);
  const sizes = () => Promise.all([box(list), box(strip), box(list.locator('.clist'))]);
  const [listWas, stripWas, rowsWas] = await sizes();
  await list.evaluate((e) => ((e as HTMLElement).style.maxWidth = '220px'));
  const [listNow, stripNow, rowsNow] = await sizes();
  // Only the line under the rows grows: the box keeps its height and the rows theirs, so nothing else moves the chat.
  expect(listNow.height).toBe(listWas.height);
  expect(rowsNow.height).toBe(rowsWas.height);
  expect(stripNow.height).toBeGreaterThan(stripWas.height + 2);
  await expect.poll(gap).toBeLessThanOrEqual(2);
});

// WebKit holds style changes back while a lazy stylesheet loads; a layout forced inside a ResizeObserver callback then
// applies them mid-pass. A stylesheet held open from the first sidebar row on makes that window wide: without the fix about
// one reload in five raised the error.
test('reload_with_a_split_raises_no_resize_observer_error', async ({ page, chatCore }) => {
  test.setTimeout(180_000);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const project = chatCore.project('nunchiro');
  const lead = chatCore.chat('Lead · plan', true, false, 'nunchiro');
  const peer = chatCore.chat('docs', true, false, 'nunchiro');
  for (const s of [lead, peer]) append(s.file, rec.user('Split this across three workers.'), rec.assistant('I started three workers.\n\n1. **builder** writes the line\n2. **audit** checks it'), rec.end());
  for (const label of ['review', 'test-run', 'builder', 'audit']) chatCore.shell(project, label);
  ownerOk(chatCore, { op: 'task', operation: 'coordinator', project, text: lead.id });
  const w = await wire(page);
  const one = { running: 1, needs_you: 0, failed: 0 };
  w.patches = { 'Lead · plan': { ready: { running: 3, needs_you: 1, failed: 1 } }, docs: { ready: one }, review: { state: 'need', ready: one }, 'test-run': { state: 'work', ready: { ...one, running: 4 } } };
  await page.route('**/held.css', async (route) => {
    await new Promise((done) => setTimeout(done, 500));
    await route.fulfill({ contentType: 'text/css', body: '' }).catch(() => {});
  });
  await page.addInitScript(() => {
    const look = new MutationObserver(() => {
      if (!document.querySelector('.tree .row.wt2')) return;
      look.disconnect();
      document.head.append(Object.assign(document.createElement('link'), { rel: 'stylesheet', href: '/held.css' }));
    });
    look.observe(document, { childList: true, subtree: true });
  });
  await page.addInitScript(([a, b]) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [a]: [{ id: 'sp-x', side: 'right', what: `session:${b}` }] })), [peer.id, lead.id]);
  await open(page, peer.id);
  for (let i = 0; i < 30; i++) {
    await page.reload();
    await expect(page.locator('[data-split-id="sp-x"] button.wline.ready')).toBeVisible();
    await page.waitForTimeout(500);
  }
  expect(errors).toEqual([]);
});

// ---------- words

test('usage_quota_keeps_each_window_beside_its_number_in_every_language', () => {
  for (const lang of LANGS) {
    const t = makeT(lang, lang);
    const all = [t('usage.v5.agyQuotaBoth', { group: 'Gemini', h5: 12, w: 34 }), t('usage.v5.agyQuota5h', { group: 'Gemini', pct: 12 }), t('usage.v5.agyQuota7d', { group: 'Gemini', pct: 34 })];
    for (const words of all) {
      expect(words, lang).toMatch(/\S\u00a0\d+%/);
      expect(words, lang).not.toMatch(/ \d+%/);
    }
    expect(all[0].match(/\u00a0\d+%/g), lang).toHaveLength(2);
  }
});

test('side_chat_notice_has_no_brackets_and_says_the_mode_once', () => {
  for (const lang of LANGS) {
    const t = makeT(lang, lang);
    expect(t('chat.side.mode'), lang).not.toMatch(/[()（）]/);
    expect(t('chat.side.notice').toLowerCase(), lang).not.toContain(t('chat.side.readOnly').toLowerCase());
  }
  expect(makeT('en', 'en')('chat.side.notice')).not.toContain('read-only');
});
