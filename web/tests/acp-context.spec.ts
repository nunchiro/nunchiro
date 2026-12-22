// An ACP agent's own report of its context (`usage_update`), through the real core: the ring appears at a turn end after
// the report, and nothing shows a number before it.
import fs from 'node:fs';
import path from 'node:path';
import type { Session } from '../src/types';
import { agentsToml, fakeAcp, owner, ownerOk, tomlEntry } from './acp-fakes';
import { addWidget } from './context-widget-seed';
import { expect, test } from './fixtures';

test('acp_context: the ring and the widget follow what the agent reports', async ({ app, core }, info) => {
  const cmd = fakeAcp(core, 'talker', 'talker 1.0');
  fs.writeFileSync(agentsToml(core), tomlEntry('talker', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'talker', hash: ownerOk(core, { op: 'acp_agent_status', name: 'talker' }).view.hash });
  const id = owner(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['talker'], model: null, effort: null, resume: null } }).Ok!.session.id as string;
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state).toBe('running');
  await app.goto('/');
  await app.locator(`.tab[data-tab="${id}"]`).click();
  const w = await addWidget(app);
  const ring = app.locator('.composer .context-ring');
  await expect(w.locator('.ctxw-why')).toHaveText('Not available: this agent does not report its context.');
  await expect(ring).toHaveCount(0);

  const box = app.locator('.cbox textarea');
  await box.fill('usage:170000:200000');
  await box.press('Enter');
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((x) => x.id === id)?.completion_seq).toBe(1);
  // The window reads again at a turn end it saw. The fake's report turn is over inside one snapshot, so a turn of a
  // second follows it, as a real agent's turn lasts.
  await box.fill(`waits:1:${path.join(core.home, 'waits')}`);
  await box.press('Enter');
  await expect(ring).toHaveAttribute('aria-label', 'Context 170k / 200k');
  await expect(w.locator('.ctxw-head b')).toHaveText('85% used');
  await expect(w.locator('.ctxw-n')).toHaveText('170K / 200K');
  await expect(w.locator('.ctxw-bar')).toHaveClass('ctxw-bar warn');
  for (const colorScheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme });
    await app.screenshot({ path: info.outputPath(`acp-context-${colorScheme}.png`) });
  }
});
