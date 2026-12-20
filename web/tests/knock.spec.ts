// The knock (mockup docs/design/draft-hold/index.html): another sender's message waiting for a gap shows as its sender's
// face at the session's tree row (an ordinary main-folder session has none: at its tab); hover says why it waits, a click offers Send now, Attach to my next prompt and Later. The
// composer shows an attached message as a chip, and tells the core when the owner types (at most every 2 s). The rows are
// written into the core's snapshots here (the fake agent cannot make another sender's row wait); the choices are read off
// the window's socket and answered there.
import { expect, test } from './fixtures';
import { apply, row, setup } from './knock-seed';
import { lowContrast } from './contrast-scan';

test('faces_per_sender_kind: a bot, the core, a session with no bot, and +n past three; the row state is unchanged', async ({ app, core }) => {
  const { w, lead, worker } = await setup(app, core);
  const rowOf = app.locator('.wtwrap', { has: app.locator('.row.wt2', { hasText: 'parser-fix' }) });
  w.edit = (s) => {
    if (s.id === lead.id) s.teammate = 'ada';
    if (s.id !== worker.id) return;
    s.send_queue = [row('k1', lead.id, 'Run the full test suite'), row('k2', 'core', 'heartbeat'), row('k3', 'nobody', 'hi'), row('k4', lead.id, 'four'), row('k5', lead.id, 'five')];
    s.send_waits = { k1: 'typing', k2: 'turn', k3: 'later', k4: 'turn', k5: 'turn' };
  };
  await apply(app, w, '.knocks .knock');
  const knocks = rowOf.locator('.knocks .knock');
  await expect(knocks).toHaveCount(3);
  await expect(knocks.nth(0)).toHaveAccessibleName('Message from Ada, waiting');
  await expect(knocks.nth(0).locator('.face')).toBeVisible();
  await expect(knocks.nth(1)).toHaveAccessibleName('Message from Nunchiro, waiting');
  await expect(knocks.nth(1).locator('.kglyph')).toHaveText('N');
  await expect(knocks.nth(2)).toHaveAccessibleName('Message from Another session, later');
  await expect(knocks.nth(2)).toHaveAttribute('data-later', 'true');
  await expect(rowOf.locator('.kmore')).toHaveText('+2');
  // The row's state class is the session's: the same with the knocks gone.
  const knocked = await rowOf.locator('.row.wt2').getAttribute('class');
  w.edit = null;
  w.again();
  await expect(rowOf.locator('.knocks')).toHaveCount(0);
  expect(await rowOf.locator('.row.wt2').getAttribute('class')).toBe(knocked);
});

test('ordinary_session_knocks_on_its_tab: a session with no sidebar row shows the face on its tab, clear of Close; one with a row shows it there only', async ({ app, core }) => {
  const { w, lead, worker } = await setup(app, core);
  w.edit = (s) => {
    if (s.id !== worker.id && s.id !== lead.id) return;
    s.send_queue = [row(`k-${s.id}`, 'core', 'Run the full test suite')];
    s.send_waits = { [`k-${s.id}`]: 'typing' };
  };
  await apply(app, w, '.knocks .knock');
  const tab = (id: string) => app.locator('.tabw', { has: app.locator(`.tab[data-tab="${id}"]`) });
  const face = tab(lead.id).locator('.knock');
  await expect(face).toHaveCount(1); // `lead` is only a name here: an ordinary session of the main folder
  await expect(tab(worker.id).locator('.knock')).toHaveCount(0);
  await expect(app.locator('.tree .knock')).toHaveCount(1);
  await tab(worker.id).click();
  await face.hover();
  await expect(app.locator('.kpop .kpop-why')).toHaveText('Goes in when you pause typing.');
  const [k, x] = [(await face.boundingBox())!, (await tab(lead.id).locator('.x').boundingBox())!];
  expect(k.x + k.width).toBeLessThanOrEqual(x.x);
  await face.click();
  await app.locator('.kpop').getByRole('button', { name: 'Send now' }).click();
  await expect.poll(() => w.sent.filter((r) => r.op === 'send_now').map((r) => r.send)).toEqual([`k-${lead.id}`]);
  await expect(tab(worker.id).locator('.tab')).toHaveAttribute('aria-selected', 'true'); // the face is not the tab
});

test('popover_and_reasons: hover shows the words and why; a click offers three choices that send their requests', async ({ app, core }) => {
  const { w, lead, worker } = await setup(app, core);
  let wait = 'typing';
  w.edit = (s) => {
    if (s.id === lead.id) s.teammate = 'ada';
    if (s.id !== worker.id) return;
    s.send_queue = [row('k1', lead.id, 'Run the full test suite and report failures before you touch the parser again.')];
    s.send_waits = { k1: wait };
  };
  await apply(app, w, '.knocks .knock');
  const knock = app.locator('.knocks .knock').first();
  const reasons: [string, string][] = [
    ['typing', 'Goes in when you pause typing.'],
    ['turn', 'Goes in when this turn ends.'],
    ['direct', 'Waiting: you are typing in the terminal.'],
    ['terminal_text', 'Waiting: your text is in the terminal.'],
    ['later', 'Later: after your next prompt.'],
    ['attached', 'Attached to your next prompt.'],
  ];
  for (const [why, line] of reasons) {
    wait = why;
    w.again();
    await knock.hover();
    await expect(app.locator('.kpop .kpop-why')).toHaveText(line);
    await expect(app.locator('.kpop .kpop-n')).toHaveText('Ada');
    await app.mouse.move(0, 0);
    await expect(app.locator('.kpop')).toHaveCount(0);
  }
  wait = 'typing';
  w.again();
  for (const [name, op] of [['Send now', 'send_now'], ['Attach to my next prompt', 'send_attach'], ['Later', 'send_later']] as const) {
    await knock.click();
    await expect(app.locator('.kpop .kpop-b')).toHaveText(/^Run the full test suite/);
    // The popover's small lines (its time, the key hints) are text: 4.5:1 or more (themes sweep).
    const smalls = (await app.locator('.kpop small').allInnerTexts()).map((s) => s.trim()).filter(Boolean);
    expect(smalls.length).toBeGreaterThan(0);
    expect((await app.evaluate(lowContrast)).filter((l) => l.split('\t')[2] === 'small.' && smalls.includes(l.split('\t').at(-1)!.trim()))).toEqual([]);
    await app.locator('.kpop').getByRole('button', { name }).click();
    await expect.poll(() => w.sent.filter((r) => r.op === op && r.send === 'k1' && r.id === worker.id).length).toBe(1);
    await expect(app.locator('.kpop')).toHaveCount(0);
  }
  await app.screenshot({ path: `../.scratch/shots/knock-row-${test.info().project.name}.png` });
});

test('first_300_characters: the preview is cut at 300 characters', async ({ app, core }) => {
  const { w, worker } = await setup(app, core);
  w.edit = (s) => {
    if (s.id !== worker.id) return;
    s.send_queue = [row('k1', 'core', 'x'.repeat(400))];
    s.send_waits = { k1: 'turn' };
  };
  await apply(app, w, '.knocks .knock');
  await app.locator('.knocks .knock').first().hover();
  await expect(app.locator('.kpop .kpop-b')).toHaveText(`${'x'.repeat(300)}…`);
});

test('chip_and_detach: an attached message shows over the composer; its × detaches it', async ({ app, core }) => {
  const { w, lead, worker } = await setup(app, core);
  w.edit = (s) => {
    if (s.id === lead.id) s.teammate = 'ada';
    if (s.id !== worker.id) return;
    s.send_queue = [row('k1', lead.id, 'Run the tests')];
    s.send_waits = { k1: 'attached' };
  };
  await apply(app, w, '.knocks .knock');
  await app.locator(`.tab[data-tab="${worker.id}"]`).click();
  const chip = app.locator('.composer .kchip');
  await expect(chip).toContainText('Attached: message from Ada');
  await app.screenshot({ path: `../.scratch/shots/knock-chip-${test.info().project.name}.png` });
  await chip.getByRole('button', { name: 'Detach the message from Ada' }).click();
  await expect.poll(() => w.sent.filter((r) => r.op === 'send_detach' && r.send === 'k1').length).toBe(1);
});

test('typing_throttle: the composer says the owner types at most once every 2 s, with no text', async ({ app, core }) => {
  const { w, worker } = await setup(app, core);
  await app.locator(`.tab[data-tab="${worker.id}"]`).click();
  const box = app.locator('.composer textarea');
  await box.click();
  await box.pressSequentially('hello there', { delay: 20 });
  const typing = () => w.sent.filter((r) => r.op === 'typing');
  await expect.poll(() => typing().length).toBe(1);
  expect(typing()[0]).toEqual({ op: 'typing', id: worker.id });
  await app.waitForTimeout(2100);
  await box.pressSequentially(' again', { delay: 20 });
  await expect.poll(() => typing().length).toBe(2);
});
