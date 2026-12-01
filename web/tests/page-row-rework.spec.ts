import { test, expect, openWindow, goTab } from './fixtures';

// One session prints a line every 0.2 s, so every snapshot the window gets differs in that one session only (its last
// activity). The window was drawn twice for each such snapshot, and each draw wrote attributes of elements that belong
// to no session at all (the file inputs of the project row and of the composer).
test('a snapshot that changes one session draws the window once and writes nothing outside that session', async ({ core, app }) => {
  const project = core.project('rework');
  const quiet = core.shell(project, 'quiet');
  const noisy = core.shell(project, 'noisy', '/bin/sh', '-c', 'while :; do echo line; sleep 0.2; done');
  let snapshots = 0;
  app.on('websocket', (ws) => ws.on('framereceived', (f) => void (typeof f.payload === 'string' && f.payload.includes('"event":"snapshot"') && snapshots++)));
  await openWindow(app);
  await goTab(app, core, quiet.id); // the printing shell's terminal is not on screen
  // Past the first reads (tabs, the tree's project list, the board), which draw the window for their own reasons.
  await app.waitForTimeout(3000);
  const from = { snapshots, draws: await draws() };
  const written = await app.evaluate(
    ([ms, id]) =>
      new Promise<string[]>((done) => {
        const seen = new Set<string>();
        const own = (n: Node) => !!(n.nodeType === 1 ? (n as Element) : n.parentElement)?.closest(`[data-tab="${id}"], [data-session="${id}"], [data-row-session="${id}"]`);
        const name = (n: Node) => ((e) => (e ? `${e.tagName.toLowerCase()}.${String(e.getAttribute('class') ?? '').split(' ')[0]}` : '?'))(n.nodeType === 1 ? (n as Element) : n.parentElement);
        const mo = new MutationObserver((list) => {
          for (const m of list) if (!own(m.target)) seen.add(`${m.type}${m.attributeName ? ` ${m.attributeName}` : ''} on ${name(m.target)}`);
        });
        mo.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
        setTimeout(() => (mo.disconnect(), done([...seen])), ms as number);
      }),
    [4000, noisy.id] as const,
  );
  const got = { snapshots: snapshots - from.snapshots, draws: (await draws()) - from.draws };
  expect(got.snapshots, 'the printing session changes the list several times a second').toBeGreaterThan(5);
  expect.soft(written, 'nothing outside the printing session is written again').toEqual([]);
  expect(got.draws, `${got.draws} draws for ${got.snapshots} snapshots`).toBeLessThan(got.snapshots * 1.5);

  function draws() {
    return app.evaluate(() => (window as unknown as { __windowDraws: number }).__windowDraws);
  }
});
