// openWindow's tab count: a short-lived session that is running when the window takes its first snapshot gets a tab
// and keeps it after it ends (useCoreLink.ts: live sessions open as tabs once). When it ended before openWindow's own
// snapshot, a count from that snapshot alone missed it (full.yml: expected 4 tabs, received 5).
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, test } from './fixtures';

test('open_window_counts_a_tab_whose_session_ended_during_the_open', async ({ app, core }) => {
  const p = core.project('brief');
  core.shell(p, 'keep');
  const flag = path.join(core.home, 'end-brief');
  // Ends once `flag` exists, so the test decides when.
  const brief = core.shell(p, 'brief', '/bin/sh', '-c', 'while [ ! -e "$0" ]; do sleep 0.02; done', flag);
  const state = () => (core.cli('snapshot', '--json').sessions as { id: string; state: string }[]).find((s) => s.id === brief.id)?.state;
  // Forced timing: "Connected", which openWindow waits for before its snapshot, stays hidden until the window shows the
  // session's tab (it saw it running) and the session has ended.
  await app.exposeFunction('endBrief', async () => {
    fs.writeFileSync(flag, '');
    await expect.poll(state).toBe('exited');
  });
  await app.addInitScript((id) => {
    const hide = document.createElement('style');
    hide.textContent = '[role="status"] { visibility: hidden !important; }';
    const tick = setInterval(() => {
      // The document has no head yet when this script runs.
      if (document.head && !hide.isConnected) document.head.append(hide);
      if (!document.querySelector(`.tab[data-tab="${id}"]`)) return;
      clearInterval(tick);
      void (window as unknown as { endBrief: () => Promise<void> }).endBrief().then(() => hide.remove());
    }, 10);
  }, brief.id);
  await openWindow(app);
  expect(state()).toBe('exited');
  await expect(app.locator(`.tab[data-tab="${brief.id}"]`)).toBeVisible();
});
