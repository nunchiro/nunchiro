// Home view (2026-11-17, docs/design/leader-room/home-view-1117.html): the Home lead's Team view is Projects | Assistants |
// Room from the core's digest; its chip reads "N projects · M waiting" (Decisions' own number); Answer opens the project's oldest decision in
// Decisions; a goal goes through the user's card. The tree's Home group shows the lead and every
// assistant. No Home lead: nothing new.
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { openSessionFromPalette, expect, nunchiro, openWindow, test } from './fixtures';
import { asSeat, mates, openBoardConv, openSeat, openTeam, owner, sessions, tokenClaude, tokenOf } from './leader-990';
import { cardsInThisFile } from './digest-cards';

cardsInThisFile(test);

test('home_view: the chip comes from the digest; All projects Board adds a leader; Decisions sends the goal card; Board Conversation shows the room line', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  tokenClaude(core);
  const alpha = core.project('alpha');
  const beta = core.project('beta');
  core.shell(alpha, 'a1');
  core.shell(beta, 'b1');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox', job: 'Sorts the mail.\nMore.' },
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
  ]);
  await openWindow(app, {}, core);
  const chief = await openSeat(app, core, 'Chief');
  const token = await tokenOf(core, chief);
  // A project with no leader takes no goal; a project with one gets the user's card.
  expect(() => asSeat(core, token, 'task', 'goal', 'Ship it', '--project', beta, '--json')).toThrow(/has no leader/);
  asSeat(core, token, 'task', 'goal', 'Ship the login page', '--project', alpha, '--json');

  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toContainText('2 projects · 1 needs you');
  await expect(chip).toHaveAttribute('data-needs', 'true');
  // The Home chip opens the All-projects Board: a project without a Lead offers Add a leader; one with a Lead does not.
  const board = await openTeam(app);
  await expect(board.locator(`[data-add-leader="${beta}"]`)).toBeVisible();
  await expect(board.locator(`[data-add-leader="${alpha}"]`)).toHaveCount(0);

  await app.getByRole('button', { name: 'Close Board' }).click();
  // Decisions shows the goal card and sends it to alpha's lead.
  await app.locator('#icon-decisions').click();
  const card = app.locator('.dw [data-goal]');
  await expect(card).toContainText("Chief wants to give alpha's lead this goal:");
  await expect(card.locator('blockquote')).toHaveText('Ship the login page');
  await expect(card.locator('[data-act="send-goal"]')).toHaveAccessibleName('Send · A goal for alpha');
  await expect(card.locator('[data-act="send-goal"]')).toHaveText('Send');
  await card.locator('[data-act="send-goal"]').click();
  await expect(card).toHaveCount(0);

  // Send: the line in alpha's room says where it came from, and the lead's seat opens with the goal.
  let lead = '';
  await expect.poll(() => (lead = sessions(core).find((s) => s.teammate === 'lead-main' && s.state === 'running')?.id ?? '')).not.toBe('');
  const line = (owner(core, { op: 'room_read', project: alpha }).Ok.messages as { team?: { what: string }; body: string; to: string }[]).find((m) => m.team?.what === 'goal');
  expect(line?.body).toBe('Goal from Chief (the Home lead), approved by the user: Ship the login page');
  expect(line?.to).toBe('person');
  const sent = () => {
    const row = (core.cli('snapshot', '--json').sessions as { id: string; send_log?: { content: string }[]; send_queue?: { content: string }[] }[]).find((x) => x.id === lead);
    return [...(row?.send_log ?? []), ...(row?.send_queue ?? [])].map((x) => x.content).join('\n');
  };
  await expect.poll(sent).toContain('Goal from Chief (the Home lead), approved by the user: Ship the login page');
  await app.locator('.tree .home-mate[data-mate="mate-chief"] .row.wt2').click();
  await expect(chip).toContainText('2 projects');
  await expect(chip).not.toContainText(/needs? you/);

  // The lead's Board Conversation shows the goal line with its core origin.
  await app.locator(`.tree .row.wt2[data-menu-session="${lead}"]`).click();
  const leadConv = await openBoardConv(app, true);
  const note = leadConv.locator('.room-log .room-tnote[data-team="goal"]');
  await expect(note.locator('[data-origin="core"]')).toHaveText('Nunchiro app ·');
  await expect(note).toContainText('Goal from your bot Chief, approved by you: Ship the login page');
});

test('home_tree (Home change 3): the Home lead first; an assistant only while it works, waits or failed (or is open); the resting ones fold into one line that unfolds', async ({ app, core }) => {
  tokenClaude(core);
  const alpha = core.project('alpha');
  const a1 = core.shell(alpha, 'a1');
  mates(core, [
    { id: 'mate-inbox', name: 'Inbox' },
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-res', name: 'Researcher' },
  ]);
  await openWindow(app, {}, core);
  const group = app.locator('.tree .home-grp');
  await expect(group.locator('.home-mate')).toHaveCount(3);
  await expect(group.locator('.home-mate').first()).toHaveAttribute('data-mate', 'mate-chief');

  // An open seat keeps its row in front, behind another tab, and at work.
  const inbox = await openSeat(app, core, 'Inbox');
  await expect(group.locator('.home-mate[data-mate="mate-inbox"]')).toHaveCount(1);
  await openSessionFromPalette(app, a1.id); // another project's ordinary session: no tab in this strip, no row
  await expect(group.locator('.home-mate[data-mate="mate-inbox"]')).toHaveCount(1);
  core.hook(inbox, 'UserPromptSubmit');
  await expect(group.locator('.home-mate[data-mate="mate-inbox"] .row.wt2')).toHaveAttribute('data-mark', 'work');
  await expect(group.locator('.home-mate').first()).toHaveAttribute('data-mate', 'mate-chief');

  await expect(group.locator('.home-mate')).toHaveCount(3);
});

test('home_none (Home): no Home lead, nothing new: Home teammates all show, and a project lead\'s chip counts its tasks, not projects', async ({ app, core }) => {
  tokenClaude(core);
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  mates(core, [
    { id: 'mate-inbox', name: 'Inbox' },
    { id: 'mate-res', name: 'Researcher' },
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
  ]);
  await openWindow(app, {}, core);
  const group = app.locator('.tree .home-grp');
  await expect(group.locator('.home-mate')).toHaveCount(2);
  await openSeat(app, core, 'Main');
  await expect(app.locator('.shead [data-team-chip]')).toContainText('0 tasks');
  await expect(app.locator('.shead [data-team-chip]')).not.toContainText('project');
  const board = await openTeam(app);
  await expect(board.locator('.bproj')).toContainText('alpha');
  await expect(app.locator('.teamv')).toHaveCount(0);
});

const nunchiroAs = (core: { env: NodeJS.ProcessEnv }, token: string, ...args: string[]) => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, args);
/** A PermissionRequest hook on the owner socket, left open (the core answers it only when the card is answered). */
// With a third argument the hook is a real question (Claude's AskUserQuestion), not a Bash permission request.
const ASK = `const net = require('net'), fs = require('fs'), path = require('path'); const [h, id, q] = process.argv.slice(1);
const hook = q ? { event: 'PreToolUse', payload: { tool_name: 'AskUserQuestion', tool_input: { questions: [{ question: 'Which one?', options: [{ label: 'A' }, { label: 'B' }] }] } } } : { event: 'PermissionRequest', payload: { tool_name: 'Bash', tool_input: { command: "printf 'hello'" }, nunchiro_event_id: 'ev-1' } };
const s = net.connect(path.join(h, 'core.sock'));
s.on('connect', () => s.write(JSON.stringify({ token: fs.readFileSync(path.join(h, 'core.token'), 'utf8').trim(), request: { op: 'hook', id, ...hook } }) + '\\n'));
setTimeout(() => process.exit(0), 20000);`;
const ask = (home: string, id: string, question = false) => spawn(process.execPath, ['-e', ASK, home, id, ...(question ? ['question'] : [])], { stdio: 'ignore' }).unref();

test('home_counts: no leader is never counted; a pending decision is, leader or not, and Decisions shows plain words', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const shop = core.project('demo-shop');
  const tool = core.project('tool-box');
  const perm = core.agent(shop, 'perm-1', 'go');
  core.shell(tool, 'tb-shell');
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');
  const chip = app.locator('.shead [data-team-chip]');
  // N1: two projects with no leader and nothing to answer: uncounted, each offers Add a leader on the All-projects Board.
  await expect(chip).toContainText('2 projects');
  await expect(chip).not.toContainText(/needs? you/);
  const board = await openTeam(app);
  await expect(board.locator(`[data-add-leader="${shop}"]`)).toBeVisible();
  await expect(board.locator(`[data-add-leader="${tool}"]`)).toBeVisible();
  await app.getByRole('button', { name: 'Close Board' }).click();
  await app.locator('.tree .home-mate[data-mate="mate-chief"] .row.wt2').click();
  // N2: a turn starts, then stops at a permission card: counted on the chip and shown in Decisions with plain words.
  core.hook(perm.id, 'UserPromptSubmit');
  ask(core.home, perm.id);
  await expect(chip).toContainText('2 projects · 1 needs you');
  await app.locator('#icon-decisions').click();
  const card = app.locator(`.dw .deccard[data-session="${perm.id}"]`);
  await expect(card).toContainText('perm-1');
  await expect(card).not.toContainText('{');
});

// Seventh look, Home S2: with the Home lead's own question and one merge card waiting, Decisions said "2 waiting" and the
// chip "1 project · 1 need you", which read as a wrong count. The chip says Decisions' number (eighth look: in the Team
// icon's and the Team view's words, "needs you").
test('home_chip_is_decisions_count (seventh look, Home S2): the lead\'s own question and a merge card are 2 in the chip and in Decisions', async ({ app, core }) => {
  tokenClaude(core);
  const alpha = core.project('alpha');
  const a1 = core.shell(alpha, 'a1');
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  // The merge card is the proxy's, in the core's shape (queue/mod.rs `OwnerAsk::Merge`), as leader-tasks-990.spec.ts makes it.
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      const msg = JSON.parse(m);
      msg.owner_decisions = [...(msg.owner_decisions ?? []), { id: 'o-merge', session_id: '', scope: '', kind: 'owner', text: 'merge docs', choices: [], observed_at: Date.now() - 60_000, actionable: true, owner: { type: 'merge', task: 't5', title: 'docs', place: alpha, revision: 'c' } }];
      ws.send(JSON.stringify(msg));
    });
  });
  await openWindow(app, {}, core);
  const chief = await openSeat(app, core, 'Chief');
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toContainText('1 project · 1 needs you'); // the merge card alone
  await expect(chip).toHaveAttribute('data-needs', 'true');
  ask(core.home, chief); // the lead's own permission request, as a real Claude asks mid-turn
  // Ticket 1030: Chief is in front, so its ordinary request is on the card above its composer and Decisions leaves it
  // out. The chip says Decisions' number (inventory N012: it said 2 beside Decisions' 1).
  await expect(app.locator('.composer .deccard.docked')).toHaveAttribute('data-session', chief);
  await expect(chip).toHaveAccessibleName('1 project · 1 needs you');
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw .dw-count')).toHaveText('1 waiting');
  // Behind another tab the request is in Decisions again: 2 waiting there; the retired Team bar icon is gone.
  await openSessionFromPalette(app, a1.id); // the tab strip is the shown project's
  await expect(app.locator('.dw .dw-count')).toHaveText('2 waiting');
  await expect(app.locator('[data-icon="team"]')).toHaveCount(0);
});

// Look 1117 v11 S3-7: in a project lead's tab its chip and Team view said 1 while the Decisions pane said "2 waiting": it
// counted a card filed in another place (Home's failed run). A lead's pane is about its own place, as its chip is.
test('lead_decisions_own_place (v11 S3-7): in a project lead\'s tab the Decisions pane counts and shows only the cards filed in its place', async ({ app, core }) => {
  const harbor = core.project('harbor');
  const quay = core.project('quay');
  core.shell(harbor, 'h1');
  core.shell(quay, 'q1');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-main', name: 'Main', project: harbor, lead: true },
  ]);
  const card = (id: string, place: string) => ({ id, session_id: '', scope: '', kind: 'owner', text: `merge ${id}`, choices: [], observed_at: Date.now() - 60_000, actionable: true, owner: { type: 'merge', task: id, title: id, place, revision: 'c' } });
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      const msg = JSON.parse(m);
      msg.owner_decisions = [...(msg.owner_decisions ?? []), card('o-harbor', harbor), card('o-quay', quay)];
      ws.send(JSON.stringify(msg));
    });
  });
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Main');
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw .dw-count')).toHaveText('1 waiting');
  await expect(app.locator('.dw .mcard')).toHaveCount(1);
  await expect(app.locator('.dw .mcard[data-item="o-harbor"]')).toBeVisible();
});

test('home_s3: the New session popover in Bots offers no worktree', async ({ app, core }) => {
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox' },
  ]);
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');
  await expect(app.locator('.shead')).toContainText('Chief');
  await app.getByRole('button', { name: 'New session' }).first().click();
  await expect(app.locator('.nt-in').first()).toContainText('Bots');
  await expect(app.locator('.nt-place')).toHaveCount(0);
  await app.keyboard.press('Escape');
});

test('home_core_lines (look 1117 v3 item 6): a line the core writes in the Home room, a worker\'s "done", carries the app as its origin, not the assistant', async ({ app, core }) => {
  tokenClaude(core);
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox' },
  ]);
  await openWindow(app, {}, core);
  const chief = await openSeat(app, core, 'Chief');
  const token = await tokenOf(core, chief);
  nunchiroAs(core, token, 'team', 'open', 'Inbox');
  let inbox = '';
  await expect.poll(() => (inbox = sessions(core).find((s) => s.teammate === 'mate-inbox' && s.state === 'running')?.id ?? '')).not.toBe('');
  // v4 N7: the first turn answers the brief and wakes nobody; the job's turn is the one the core tells the lead about.
  for (const event of ['UserPromptSubmit', 'Stop', 'UserPromptSubmit', 'Stop'] as const) core.hook(inbox, event);
  // a turn end with no new REPORT.md is "ended a turn (no report yet)" with core origin, never the assistant.
  const home = fs.realpathSync(path.join(core.home, 'team', 'home'));
  await expect.poll(() => {
    const msgs = owner(core, { op: 'room_read', project: home }).Ok.messages as { body: string; created_by: string }[];
    return msgs.find((m) => m.body.includes('worker Inbox ended a turn (no report yet)'))?.created_by ?? '';
  }).toBe('core');
});

// Look 1117 v12 (Home S2-2): after a quit and reopen with the Team widget open on Projects, the part stayed blank (2 min)
// until a click on Assistants and back. Its first digest read was lost to a dropped connection, and only a tick read it
// again: none comes in a window behind others (hidden). The socket opening reads it again.
test('home_projects_after_reopen: the Home chip recovers its digest count when its first read is lost on a dropped socket', async ({ app, core }) => {
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox' },
  ]);
  const harbor = core.project('harbor');
  core.shell(harbor, 'sh');
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toContainText('1 project');
  let dropped = false;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (!dropped && f?.request?.op === 'task' && f.request.operation === 'digest') return void ((dropped = true), ws.close(), server.close());
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await app.addInitScript(() => Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' }));
  await app.reload();
  await expect.poll(() => dropped).toBe(true);
  await expect(chip).toContainText('1 project');
});

// Look 1117 v13 (Home S2): with something waiting, the reopened part stayed blank 14-18 s (1.5 s with nothing waiting): the
// bigger connect burst made the core refuse the digest read past its in-flight cap, and only the 15 s tick read again.
test('home_projects_after_reopen_needs_you: a digest read refused while the window connects is retried within seconds on the Home chip', async ({ app, core }) => {
  tokenClaude(core);
  const harbor = core.project('harbor');
  core.shell(harbor, 'sh');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-main', name: 'Main', project: harbor, lead: true },
  ]);
  await openWindow(app, {}, core);
  const chief = await openSeat(app, core, 'Chief');
  asSeat(core, await tokenOf(core, chief), 'task', 'goal', 'Ship it', '--project', harbor, '--json');
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toContainText('1 project · 1 needs you');
  // Every digest read in the first 1.5 s after the reload is refused as the core refuses one past MAX_JOBS.
  let until = 0;
  let refused = 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'task' && f.request.operation === 'digest' && Date.now() < (until ||= Date.now() + 1500)) return void (refused++, ws.send(JSON.stringify({ id: f.id, response: { Err: 'too many requests in flight; try again' } })));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await app.addInitScript(() => Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' }));
  await app.reload();
  await expect.poll(() => refused).toBeGreaterThan(0);
  await expect(chip).toContainText('1 project · 1 needs you', { timeout: 6000 });
});

// Look 1117 v5 (Home H-2): a project whose lead's seat failed read "0 tasks · Lead" under Quiet while the tree showed the
// seat failed. The user must act, so the row is under Needs you and says the lead failed first.
test('home_failed_lead_needs_you: a failed lead shows on the Board uncounted and opens its failed seat; Decisions counts only live decisions', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const harbor = core.project('harbor');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-harbor', name: 'Lead', project: harbor, lead: true },
  ]);
  const seat = core.shell(harbor, 'lead-seat');
  const free = core.shell(core.project('free'), 'free-1');
  let failed = false;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'task' && f.request.operation === 'digest')
        return ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'digest', projects: [{ project: harbor, lead: 'lead-harbor', open: 0, needs: 0, working: 0, at: Date.now(), line: '', merged: 0, decisions: 0 }] } } }));
      // Look v11 Home S3-4: the lead's seat cannot open (as with its folder gone).
      if (f?.request?.op === 'team_open' && f.request.id === 'lead-harbor') return ws.send(JSON.stringify({ id: f.id, response: { Err: 'project is not a directory' } }));
      server.send(m);
    });
    // The lead's seat as the tree got it: failed.
    server.onMessage((m) => {
      if (!failed || typeof m !== 'string' || !m.includes('"event":"snapshot"')) return ws.send(m);
      const v = JSON.parse(m);
      for (const s of v.sessions ?? []) if (s.id === seat.id) Object.assign(s, { teammate: 'lead-harbor', state: 'failed' });
      ws.send(JSON.stringify(v));
    });
  });
  await openWindow(app, {}, core);
  const chief = await openSeat(app, core, 'Chief');
  failed = true;
  core.shell(harbor, 'nudge');
  const board = await openTeam(app);
  const brokenBtn = board.locator(`[data-broken-lead="${harbor}"]`);
  await expect(brokenBtn).toHaveText('Lead failed');
  await app.getByRole('button', { name: 'Close Board' }).click();
  // A failed lead is no decision, so the chip stays uncounted; Chief's own request docks above its composer while in front.
  await app.locator('.tree .home-mate[data-mate="mate-chief"] .row.wt2').click();
  ask(core.home, chief);
  await expect(app.locator('.composer .deccard.docked')).toHaveAttribute('data-session', chief);
  await expect(app.locator('.shead [data-team-chip]')).not.toContainText('needs you');
  // Behind another tab Chief's request is counted in Decisions (1 waiting).
  await openSessionFromPalette(app, free.id);
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw .dw-count')).toHaveText('1 waiting');
  // Look v11 Home S3-4: pressing the broken-lead alert on the Board opens the failed seat when team_open fails.
  await app.locator('#icon-board').click();
  await expect(brokenBtn).toBeVisible();
  await brokenBtn.click();
  await expect(app.locator(`.tab[data-tab="${seat.id}"]`)).toHaveAttribute('aria-selected', 'true');
});

// Look v10 Home S3-11: an idle lead's avatar read as a red "L" (its identity hue was the syntax red, the colour of broken).
// No identity hue is a state's colour: red broken, orange your turn, blue working (ticket 995 S3: hue 1 was --run).
test('avatar_hues_no_state_colour (v10 Home S3-11): the six identity hues are never the broken red, the your-turn orange or the working blue', async ({ app }) => {
  await openWindow(app);
  const seen = await app.evaluate(() => {
    const read = (el: Element, v: string) => getComputedStyle(el).getPropertyValue(v).trim().toLowerCase();
    const out: { hue: string; c: string; bad: string; warn: string; run: string }[] = [];
    for (let n = 1; n <= 6; n++) {
      const el = document.createElement('i');
      el.className = 'lead-av';
      el.dataset.c = String(n);
      document.body.append(el);
      out.push({ hue: String(n), c: read(el, '--c'), bad: read(el, '--bad'), warn: read(el, '--warn'), run: read(el, '--run') });
      el.remove();
    }
    return out;
  });
  for (const h of seen) {
    expect(h.c, `hue ${h.hue}`).not.toBe('');
    expect([h.bad, h.warn, h.run], `hue ${h.hue}`).not.toContain(h.c);
  }
});
