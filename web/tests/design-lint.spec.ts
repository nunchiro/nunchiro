// Design lint ratchets: regression guards for visual-craft anti-patterns in the composer, its menu, the Needs-You tray
// the Diff header, and pointer targets on the tree, Usage and Machines.
import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, REPO, stripAbove, test } from './fixtures';
import { injectPending, item } from './agent-pane';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const SETTINGS_KEY = 'nunchiro.settings.v1';

const put = (dir: string, rel: string, text: string) => {
  fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
  fs.writeFileSync(path.join(dir, rel), text);
};

function setupComposerProject(core: Core, name = 'design-lint-demo') {
  const p = core.project(name);
  execFileSync('git', ['init', '-q'], { cwd: p });
  put(p, '.claude/commands/ship.md', '# ship\n');
  put(p, '.claude/skills/tdd-lite/SKILL.md', '# tdd-lite\n');
  put(p, 'README.md', '# readme\n');
  return core.cli('session', 'start', '--kind', 'claude', '--project', p, '--label', 'claude', '--model', 'never').session as { id: string };
}

const agent = (core: Core, label: string) => core.agent(core.project('agents'), label, 'never-created');

const openTab = async (page: Page, id: string) => {
  await page.locator(`.tab[data-tab="${id}"]`).click();
  await expect(page.locator(`.chat[data-session="${id}"]`)).toBeVisible();
};

const tray = (page: Page) => page.locator('[data-needs-you-tray]');

function boxesOverlap(a: { x: number; y: number; width: number; height: number }, b: { x: number; y: number; width: number; height: number }): number {
  const ox = Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x));
  const oy = Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y));
  return ox * oy;
}

test('composer_menu_hint_never_fixed_and_zero_pill_overlap_en_and_ko', async ({ app, core }) => {
  setupComposerProject(core);
  await openWindow(app, {}, core);

  const checkMenuHint = async (locale: 'en' | 'ko') => {
    const ta = app.locator('.cbox textarea:not(.hoff-edit)').first();
    await ta.click();
    await ta.fill('');
    await ta.pressSequentially('/');
    const menu = app.locator('.composer-menu');
    await expect(menu).toBeVisible();

    const pills = menu.locator('.pills');
    const allPill = pills.locator('.pill[aria-selected="true"]').first();
    const hint = pills.locator(':scope > span').first();
    await expect(allPill).toBeVisible();
    await expect(hint).toBeVisible();

    const pos = await hint.evaluate((el) => getComputedStyle(el).position);
    expect(pos, `${locale}: composer menu hint must not compute to position: fixed`).not.toBe('fixed');

    const anyFixed = await menu.evaluate((root) =>
      Array.from(root.querySelectorAll('*')).some((el) => getComputedStyle(el).position === 'fixed'),
    );
    expect(anyFixed, `${locale}: no descendant inside .composer-menu may compute to position: fixed`).toBe(false);

    const pillBox = (await allPill.boundingBox())!;
    const hintBox = (await hint.boundingBox())!;
    expect(boxesOverlap(pillBox, hintBox), `${locale}: menu hint overlaps selected All pill`).toBe(0);
    expect(hintBox.x, `${locale}: menu hint should sit to the right of the All pill`).toBeGreaterThanOrEqual(pillBox.x + pillBox.width - 0.5);

    await ta.press('Escape');
    await expect(menu).toHaveCount(0);
  };

  await checkMenuHint('en');

  // Switch locale to Korean and verify the same invariant holds.
  await app.evaluate(
    (k) => localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), language: 'ko' })),
    SETTINGS_KEY,
  );
  await app.reload();
  await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
  await expect(app.locator('.cbox textarea:not(.hoff-edit)').first()).toBeVisible();

  await checkMenuHint('ko');
});

test('needs_you_tray_qcard_btn_fits_without_vertical_clip_and_zero_layout_shift', async ({ app, core }) => {
  stripAbove(core);
  const a = agent(core, 'alpha');
  const b = agent(core, 'beta');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  await expect(tray(app)).toBeVisible();
  const emptyTray = (await tray(app).boundingBox())!;
  expect(emptyTray.height).toBeGreaterThanOrEqual(24);

  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run npm test?', actionable: true }];
  state.push();

  const card = tray(app).locator('.qcard[data-item]').first();
  await expect(card).toBeVisible({ timeout: 10_000 });

  const populatedTray = (await tray(app).boundingBox())!;
  expect(Math.round(populatedTray.y), 'tray top must not shift on arrival').toBe(Math.round(emptyTray.y));
  expect(Math.round(populatedTray.height), 'tray height must not shift on arrival').toBe(Math.round(emptyTray.height));

  const cardBox = (await card.boundingBox())!;
  const cardBorders = await card.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { top: parseFloat(cs.borderTopWidth) || 0, bottom: parseFloat(cs.borderBottomWidth) || 0 };
  });
  const innerTop = cardBox.y + cardBorders.top;
  const innerBottom = cardBox.y + cardBox.height - cardBorders.bottom;
  const openBtn = card.locator('.btn.qopen');
  await expect(openBtn).toBeVisible();
  const btnBox = (await openBtn.boundingBox())!;

  expect(btnBox.y, 'Open button top clipped by .qcard inner box').toBeGreaterThanOrEqual(innerTop - 0.25);
  expect(btnBox.y + btnBox.height, 'Open button bottom clipped by .qcard inner box').toBeLessThanOrEqual(innerBottom + 0.25);
});

test('needs_you_tray_long_korean_who_truncates_preserving_what_and_open_btn', async ({ app, core }) => {
  stripAbove(core);
  const a = agent(core, 'alpha');
  const longKoreanName = '한국어긴세션이름테스트프로젝트실행환경검증및디자인린트자동화시나리오확인용아주긴세션라벨예시입니다추가문자열열글자더추가함';
  expect(longKoreanName.length).toBeGreaterThanOrEqual(60);
  const b = agent(core, longKoreanName);
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run workspace verification suite and report results?', actionable: true }];
  state.push();

  const card = tray(app).locator('.qcard[data-item]').first();
  await expect(card).toBeVisible({ timeout: 10_000 });

  const who = card.locator('.who');
  const what = card.locator('.what');
  const openBtn = card.locator('.btn.qopen');

  const whoStyle = await who.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { overflow: cs.overflow, textOverflow: cs.textOverflow, whiteSpace: cs.whiteSpace };
  });
  expect(whoStyle.overflow).toBe('hidden');
  expect(whoStyle.textOverflow).toBe('ellipsis');

  const cardBox = (await card.boundingBox())!;
  const whoBox = (await who.boundingBox())!;
  const whatBox = (await what.boundingBox())!;
  const openBox = (await openBtn.boundingBox())!;

  expect(whoBox.width, '.qcard .who must not exceed 35% of card width').toBeLessThanOrEqual(cardBox.width * 0.35 + 1);
  expect(whatBox.width, '.qcard .what must retain meaningful readable width').toBeGreaterThanOrEqual(100);
  expect(openBox.width, 'Open button must have positive visible width').toBeGreaterThan(20);
  expect(openBox.x + openBox.width, 'Open button must stay completely inside .qcard').toBeLessThanOrEqual(cardBox.x + cardBox.width + 0.5);
});

/** Paints `role` on a probe so a token compares as the computed rgb() the browser draws, not as its written form. */
const tokenRgb = (page: Page, role: string) =>
  page.evaluate((r) => {
    const probe = document.createElement('div');
    probe.style.background = `var(${r})`;
    document.body.append(probe);
    const bg = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return bg;
  }, role);

/** WCAG relative luminance of an rgb()/rgba() string composited over `under` (both computed colours). */
function luminance(rgb: string, under = 'rgb(255, 255, 255)'): number {
  const parse = (s: string) => (s.match(/[\d.]+/g) ?? []).map(Number);
  const [r, g, b, a = 1] = parse(rgb);
  const [ur, ug, ub] = parse(under);
  const ch = (c: number, u: number) => {
    const v = (c * a + u * (1 - a)) / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * ch(r, ur) + 0.7152 * ch(g, ug) + 0.0722 * ch(b, ub);
}

for (const [scheme, theme] of [
  ['light', 'Stone Light'],
  ['dark', 'Warm Charcoal'],
] as const)
  test(`composer_cbox_is_the_raised_tier_with_one_hairline_and_no_inner_ring_${scheme}`, async ({ app, core }) => {
    setupComposerProject(core);
    await app.emulateMedia({ colorScheme: scheme });
    await openWindow(app, {}, core);
    await expect(app.locator('html')).toHaveAttribute('data-theme', scheme);
    const box = app.locator('.composer .cbox').first();
    await expect(box).toBeVisible();

    const got = await box.evaluate((el) => {
      const ground = getComputedStyle(el.closest('.composer')!).backgroundColor;
      const ta = el.querySelector('textarea:not(.hoff-edit)')!;
      return { bg: getComputedStyle(el).backgroundColor, shadow: getComputedStyle(el).boxShadow, ground, taShadow: getComputedStyle(ta).boxShadow, taBorder: getComputedStyle(ta).borderTopWidth };
    });
    expect(got.bg, `${theme}: the composer paints --raised`).toBe(await tokenRgb(app, '--raised'));
    expect(got.taShadow, `${theme}: no 1px ring inside the composer box`).toBe('none');
    expect(got.taBorder).toBe('0px');
    expect(got.shadow, `${theme}: one inset hairline in --line draws the box edge`).toBe(`${await tokenRgb(app, '--line')} 0px 0px 0px 1px inset`);
    // Tier order: the box lifts off the ground it sits on (--panel under a chat, --page otherwise) in both themes.
    const page = await tokenRgb(app, '--page');
    expect(luminance(got.bg, page), `${theme}: composer must be lighter than its ground (tier inversion)`).toBeGreaterThan(luminance(got.ground, page));
    expect(luminance(await tokenRgb(app, '--raised'))).toBeGreaterThan(luminance(await tokenRgb(app, '--panel')));
    expect(luminance(await tokenRgb(app, '--panel'))).toBeGreaterThan(luminance(page));
  });

test('composer_menu_selected_row_uses_select_bg_and_a_2px_ink_bar_in_both_defaults', async ({ app, core }) => {
  setupComposerProject(core);
  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme });
    if (scheme === 'light') await openWindow(app, {}, core);
    await expect(app.locator('html')).toHaveAttribute('data-theme', scheme);
    const ta = app.locator('.cbox textarea:not(.hoff-edit)').first();
    await ta.click();
    await ta.fill('');
    await ta.pressSequentially('/');
    const menu = app.locator('.composer-menu');
    await expect(menu).toBeVisible();
    const sel = menu.locator('.i[aria-selected="true"]').first();
    await expect(sel).toBeVisible();
    const css = await sel.evaluate((el) => ({ bg: getComputedStyle(el).backgroundColor, shadow: getComputedStyle(el).boxShadow }));
    expect(css.bg, `${scheme}: selected row paints --select-bg, not the 5% hover tint`).toBe(await tokenRgb(app, '--select-bg'));
    expect(css.bg).not.toBe(await tokenRgb(app, '--tint-1'));
    expect(css.shadow, `${scheme}: selected row carries a 2px ink bar`).toBe(`${await tokenRgb(app, '--text')} 2px 0px 0px 0px inset`);
    const other = menu.locator('.i[aria-selected="false"]').first();
    if (await other.count()) expect(await other.evaluate((el) => getComputedStyle(el).boxShadow)).toBe('none');
    await ta.press('Escape');
    await expect(menu).toHaveCount(0);
  }
});

test('queue_css_reads_only_book_roles_and_qcard_has_no_outer_box', () => {
  const css = fs.readFileSync(path.join(REPO, 'web/src/queue/queue.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  expect(css.match(/var\(--g[0-7]\)/g) ?? [], 'legacy --g0 to --g7 aliases in queue.css').toEqual([]);
  const qcard = css.match(/(?:^|\n)\.qcard\s*\{([^}]*)\}/)?.[1] ?? '';
  expect(qcard, '.qcard block found').not.toBe('');
  expect(qcard, '.qcard keeps no 1px outer box').not.toMatch(/(?:^|\s)border\s*:\s*1px/);
  expect(qcard, '.qcard keeps its 3px signal mark').toMatch(/border-left\s*:\s*3px solid var\(--signal\)/);
});

test('diff_header_title_base_and_label_truncate_with_ellipsis_in_korean', async ({ app, core }) => {
  const p = core.project('diff-ko');
  const git = (...a: string[]) => execFileSync('git', ['-C', p, '-c', 'user.name=t', '-c', 'user.email=t@example.com', ...a]);
  git('init', '-q', '-b', 'main');
  put(p, 'a.txt', 'a\n');
  git('add', '-A');
  git('commit', '-q', '-m', 'init');
  put(p, 'a.txt', 'a changed\n');
  core.shell(p, '한국어로아주길게이어지는세션라벨과작업트리브랜치이름표시용예시문자열입니다끝까지'.repeat(2));
  await openWindow(app, {}, core);
  await app.evaluate(
    (k) => localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), language: 'ko' })),
    SETTINGS_KEY,
  );
  await app.reload();
  await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
  const head = app.locator('aside.diff > .ph');
  // The right bar's Diff button keeps its name in Korean ("Diff").
  if (!(await head.isVisible())) await app.locator('nav').getByRole('button', { name: 'Diff', exact: true }).first().click();
  await expect(head).toBeVisible();
  for (const sel of ['.pt-t', '.dbase', '.r']) {
    const part = head.locator(sel);
    await expect(part, `${sel} present`).toHaveCount(1);
    const cs = await part.evaluate((el) => {
      const c = getComputedStyle(el);
      return { overflow: c.overflowX, textOverflow: c.textOverflow, whiteSpace: c.whiteSpace, minWidth: c.minWidth };
    });
    expect(cs, `${sel}: ellipsis, one line`).toMatchObject({ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' });
    expect(cs.minWidth, `${sel}: may shrink below its text`).not.toBe('auto');
  }
  // The long Korean label is cut with an ellipsis on one line, never wrapped or clipped mid-glyph by the 26px head.
  const label = head.locator('.r');
  const m = await label.evaluate((el) => ({ sw: el.scrollWidth, cw: el.clientWidth, h: el.getBoundingClientRect().height }));
  expect(m.sw, 'label overflows and truncates').toBeGreaterThan(m.cw);
  expect(m.h, 'label stays on one line').toBeLessThanOrEqual(20);
});

// Ratchets: pointer targets of 24px or more, 11px map text, and no pill on top of a control.
type Box = { x: number; y: number; width: number; height: number };

/** Answers the reads in `answer` in the core's place; `snapshot` may change each snapshot before the page reads it. */
async function mockCore(
  page: Page,
  answer: (r: { op: string; label?: string; machine?: string; request?: { op: string } }) => object | undefined,
  snapshot?: (sessions: Record<string, unknown>[]) => void,
) {
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      const own = frame?.request ? answer(frame.request) : undefined;
      if (own) ws.send(JSON.stringify({ id: frame.id, response: 'Err' in own ? own : { Ok: own } }));
      else server.send(m);
    });
    server.onMessage((m) => {
      const frame = snapshot && typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.event !== 'snapshot') return ws.send(m);
      snapshot!(frame.sessions ?? []);
      ws.send(JSON.stringify(frame));
    });
  });
}

const peer = (machine: string, state = 'up') => ({
  machine,
  status: 'x',
  error: null,
  channel: { state, since_ms: 0, local_protocol: 2, latency_ms: 25 },
  access: 'auto',
  projects: {},
  active_workers: 0,
  policy: { placement: 'normal', pacing: 'automatic', max_workers: null, role_note: null },
  folders: {},
});

/** Every visible match is at least `--hit` (24px) on both sides; 23.94px fails. */
async function expectHitTargets(page: Page, selector: string, label: string) {
  await expect(page.locator(selector).first(), `${label}: ${selector} present`).toBeVisible();
  const small = await page.locator(selector).evaluateAll((els) =>
    els
      .map((e) => ({ r: e.getBoundingClientRect(), name: `${e.className} "${(e.getAttribute('aria-label') ?? e.textContent ?? '').trim().slice(0, 30)}"` }))
      .filter(({ r }) => r.width > 0 && r.height > 0 && (r.width < 23.99 || r.height < 23.99))
      .map(({ r, name }) => `${name} ${r.width.toFixed(2)}x${r.height.toFixed(2)}`),
  );
  expect(small, `${label}: ${selector} below 24px`).toEqual([]);
}

async function openSettingsPage(page: Page, id: 'machines' | 'usage') {
  await openSettings(page);
  await goPage(page, id);
}

const setLanguage = async (page: Page, language: 'en' | 'ko') => {
  await page.evaluate(([k, l]) => localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), language: l })), [SETTINGS_KEY, language]);
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('lang', language);
};

test('usage_freshness_pills_stay_in_flow_and_never_cover_the_toolbar_dark_light_en_ko', async ({ app, core }) => {
  core.shell(core.project('usage-pills'), 'alpha');
  const peers = ['macbook-pro', 'studio-display-room', 'linux-build-box'];
  await mockCore(app, (r) => {
    if (r.op === 'machine_status') return { type: 'machines', machines: peers.map((p) => peer(p, 'down')) };
    if (r.op === 'remote') return { Err: 'offline: machine unreachable' };
  });
  await openWindow(app);
  await openSettingsPage(app, 'usage'); // in English; a reload keeps Settings open on this page
  for (const [scheme, language] of [['dark', 'en'], ['light', 'ko']] as const) {
    await app.emulateMedia({ colorScheme: scheme });
    await setLanguage(app, language);
    await app.locator('#s-usage [data-mode="cost"]').click(); // the view with the most controls
    const cues = app.locator('#s-usage [data-machine-cue]');
    await expect(cues).toHaveCount(peers.length);
    // The bare `.offline` class is the terminal's floating banner: it lifts anything that wears it out of the flow.
    await expect(app.locator('#s-usage .offline')).toHaveCount(0);
    const positions = await cues.evaluateAll((els) => els.map((e) => getComputedStyle(e).position));
    expect(positions, `${scheme} ${language}`).toEqual(peers.map(() => 'static'));
    // All at one moment: the Breakdown goes when the answer has no records, and a list read one by one would wait for its buttons.
    const controls: Box[] = await app.locator('#s-usage select:visible, #s-usage button:visible').evaluateAll((els) => els.map((e) => e.getBoundingClientRect().toJSON() as Box));
    expect(controls.length, `${scheme} ${language}: the toolbar is there`).toBeGreaterThan(8);
    for (const cue of await cues.all()) {
      const box = (await cue.boundingBox())!;
      for (const c of controls) expect(boxesOverlap(box, c), `${scheme} ${language}: a pill covers a control`).toBe(0);
    }
  }
});

test('usage_tabs_and_provider_tiles_are_24px_targets', async ({ app, core }) => {
  core.shell(core.project('usage-hits'), 'alpha');
  const day = Math.floor(Date.now() / 86_400_000);
  const used = { tokens: 100_000, cost_micro: 1_000_000 };
  const row = { key: 'claude', tokens: used.tokens, parts: [50_000, 20_000, 10_000, 20_000], cost_micro: used.cost_micro, cache_saved_micro: 0, unpriced: 0, turns: 3, sessions: 1 };
  const detail = {
    days: 30,
    total: { ...row, turns: 3 },
    active_days: 1,
    first_day: day,
    daily: [used.tokens],
    hours: [],
    series: [{ start: day * 86_400, span_secs: 86_400, day, span_days: 1, claude: used, codex: used, antigravity: used }],
    agents: [row, { ...row, key: 'codex' }],
    models: [],
    folders: [],
    sessions: [],
    partial: false,
  };
  await mockCore(app, (r) => (r.op === 'usage_detail' ? { type: 'usage_detail', detail } : undefined));
  await openWindow(app);
  await openSettingsPage(app, 'usage');
  await app.locator('#s-usage [data-mode="cost"]').click();
  await expectHitTargets(app, '#s-usage [data-spot]', 'usage');
  await app.locator('#s-usage [data-spot="claude"]').click();
  await expectHitTargets(app, '#s-usage [data-spot-clear]', 'usage');
  await expectHitTargets(app, '#s-usage .u5-seg button', 'usage');
});

test('tree_count_pill_and_machine_filter_are_24px_targets', async ({ app, core }) => {
  const p = core.project('tree-hits');
  const lead = core.shell(p, 'lead').id;
  core.shell(p, 'kid');
  await mockCore(
    app,
    (r) => {
      if (r.op === 'machine_status' && !r.label) return { type: 'machines', machines: [{ machine: 'macbook', status: 'x', channel: { state: 'up' }, access: 'full' }] };
    },
    (sessions) => {
      for (const s of sessions) {
        if (s.label === 'lead') s.kind = 'claude';
        if (s.label === 'kid') s.parent = lead;
      }
    },
  );
  await openWindow(app, {}, core);
  await expectHitTargets(app, '.tree .cpill-hit', 'tree');
  await expectHitTargets(app, '.mfilter', 'sidebar');
  const filter = await app.locator('.mfilter').evaluate((e) => ({ h: e.getBoundingClientRect().height, size: getComputedStyle(e).fontSize }));
  expect(filter).toEqual({ h: 26, size: '12px' });
});

test('machines_map_with_7_machines_keeps_11px_text_24px_targets_and_a_true_star', async ({ app, core }) => {
  core.shell(core.project('map-hits'), 'alpha');
  const names = ['macbook', 'studio', 'mini', 'linux-box', 'vps', 'lab'];
  const machines = () => names.map((n) => peer(n, n === 'vps' ? 'reconnecting' : 'up'));
  await mockCore(app, (r) => {
    if (r.op === 'machine_status' && !r.label)
      return { type: 'machines', machines: machines(), local: { label: 'This Mac', active_workers: 1, max_workers: null }, fleet: { runs_on: 'this' }, totals: { writable_machines: 7, read_only_machines: 0, active_workers: 1, capacity: 24 } };
    if (r.op === 'machine_status') return { type: 'machines', machines: machines().filter((m) => m.machine === r.label) };
    if (r.op === 'machine_details') return { type: 'machine_details', machines: names.map((n) => ({ machine: n, host: n, user: null, port: null, keys: [], fingerprint: null, channel: { state: 'up', since_ms: 0, local_protocol: 2 }, access: 'auto', projects: {} })), local: { label: 'This Mac', active_workers: 1 } };
    if (r.op === 'links') return { type: 'links', machine_id: 'this', links: names.map((n) => ({ from: 'this', to: n, alias: n, access: 'auto', transport: 'ssh', state: 'standby', editable: true })) };
    if (r.op === 'machine_aliases') return { type: 'machine_aliases', aliases: [] };
  });
  await openWindow(app);
  await openSettingsPage(app, 'machines');
  const map = app.locator('.machines-page .mach-map');
  await expect(map).toBeVisible();
  await expect(map.locator('[data-machine-node]')).toHaveCount(names.length + 1);

  const zoom = Number(await map.getAttribute('data-zoom')) / 100;
  const tiny = await map.locator('.mach-stage').evaluate((stage, z) => {
    const out: string[] = [];
    const walk = document.createTreeWalker(stage, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const text = n.textContent!.trim();
      const px = parseFloat(getComputedStyle(n.parentElement!).fontSize) * z;
      if (text && px < 11) out.push(`${text}: ${px.toFixed(1)}px`);
    }
    return out;
  }, zoom);
  expect(tiny, 'map text below 11px').toEqual([]);
  await expectHitTargets(app, '.machines-page .mach-map button', 'machines map');
  await expectHitTargets(app, '.machines-page .mach-view button', 'machines view switch');

  // Every line starts at the same point on This Mac, and no line crosses another machine's card.
  const starts = await map.locator('[data-edge]').evaluateAll((edges) =>
    edges.map((e) => {
      const path = e.querySelector('path.mach-edge-path') as SVGPathElement;
      const svg = e.querySelector('svg')!.getBoundingClientRect();
      const a = path.getPointAtLength(0);
      return `${Math.round(svg.x + a.x)},${Math.round(svg.y + a.y)}`;
    }),
  );
  expect(new Set(starts).size, `edge starts: ${starts.join(' ')}`).toBe(1);
  const lefts = await map.locator('.mach-map-peers .mach-node').evaluateAll((els) => new Set(els.map((e) => Math.round(e.getBoundingClientRect().x))).size);
  expect(lefts, 'one column of peers').toBe(1);
  // A reconnecting peer's card says the same as its line.
  await expect(map.locator('[data-machine-node="vps"] .mach-node-meta')).toContainText('Reconnecting');
  await expect(map.locator('[data-machine-node="vps"] .mach-node-meta')).not.toContainText('Offline');

  await map.locator('[data-machine-node="studio"]').click();
  await expectHitTargets(app, '.machines-page .mach-detail button:not(.mach-link)', 'machine detail');
});
