import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, REPO, test } from './fixtures';

for (const key of ['Enter', 'Control+Enter']) {
  test(`Design first stays on after an unsaved composer send with ${key}`, async ({ app, core }) => {
    const project = core.project('notes');
    fs.copyFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode'), path.join(core.home, 'bin/claude'));
    const lead = core.agent(project, 'Lead', 'test');
    const log = path.join(core.home, `stdin-${lead.id}.log`);
    expect(core.windowAsk({ op: 'task', operation: 'coordinator', project, text: lead.id }).Err).toBeUndefined();
    const received = () => {
      if (!fs.existsSync(log)) return '';
      const hex = fs.readFileSync(log, 'utf8').replace(/READ |\n/g, '');
      return Buffer.from(hex, 'hex').toString().replace(/\x1b\[20[01]~/g, '');
    };
    // Finish the Room turn that names the coordinator before testing a user send.
    const wake = '1 new message: run nunchiro agent check\r';
    await expect.poll(received).toBe(wake);
    core.turn(lead.id);
    await openWindow(app);
    await app.locator(`.tab[data-tab="${lead.id}"]`).click();
    const box = app.locator('.composer textarea');
    await expect(box).toBeVisible();
    // The coordinator snapshot has loaded the initial state. A folder now prevents replacement.
    fs.mkdirSync(path.join(core.home, 'project-notes.json', 'occupied'), { recursive: true });
    const phrase = 'Design it with me first.';
    if (key === 'Control+Enter') {
      core.hook(lead.id, 'UserPromptSubmit');
      await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop');
    }
    await box.fill(phrase);
    await box.press(key);
    await expect(app.getByRole('alert').filter({ hasText: 'Design first is on but was not saved' })).toBeVisible();
    if (key === 'Control+Enter') core.hook(lead.id, 'Stop');
    await expect.poll(received).toBe(wake + phrase + '\r');
    await expect(box).toHaveValue('');
    expect(received()).toBe(wake + phrase + '\r');
  });
}
