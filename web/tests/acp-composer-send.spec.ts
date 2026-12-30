// An ACP agent has no terminal: the composer's words reach it as one prompt (sessions.rs SendText, composer), and the
// Enter the composer sends after them is no failure. Before, the core refused the words with "session is not running"
// and the window showed that refusal under the box.
import fs from 'node:fs';
import path from 'node:path';
import type { Session } from '../src/types';
import { agentsToml, fakeAcp, owner, ownerOk, tomlEntry } from './acp-fakes';
import { expect, test } from './fixtures';
import { EN, TABLES } from './i18n-tables';

test('acp_composer_send: typed words reach an ACP agent as one prompt, with no refusal shown', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'talker', 'talker 1.0');
  fs.writeFileSync(agentsToml(core), tomlEntry('talker', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'talker', hash: ownerOk(core, { op: 'acp_agent_status', name: 'talker' }).view.hash });
  const id = owner(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['talker'], model: null, effort: null, resume: null } }).Ok!.session.id as string;
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state).toBe('running');
  await app.goto('/');
  await app.locator(`.tab[data-tab="${id}"]`).click();
  const box = app.locator('.cbox textarea');
  await expect(box).toHaveAttribute('placeholder', 'Ask anything. @ files & apps, # sessions');
  await box.fill('hello from the composer');
  await box.press('Enter');
  const log = path.join(core.home, 'talker.log');
  // The agent makes its log at its first message, which may come after the first poll: no file yet is no prompt yet.
  const prompts = () =>
    (fs.existsSync(log) ? fs.readFileSync(log, 'utf8') : '')
      .split('\n')
      .flatMap((l) => {
        try {
          const m = JSON.parse(l);
          return m.method === 'session/prompt' ? [m.params.prompt[0].text as string] : [];
        } catch {
          return [];
        }
      });
  await expect.poll(prompts).toEqual(['hello from the composer']);
  // The refusal's line ("That session has ended.") is not shown, and the box is empty (nothing was given back).
  await expect(app.getByText('That session has ended.')).toHaveCount(0);
  await expect(box).toHaveValue('');
});

// A server that is added here goes to Claude and Codex only, so a restart would give an ACP agent nothing.
test('acp_no_server_offer: a pasted claude mcp add line stays an ordinary prompt, and the agent runs on', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'talker', 'talker 1.0');
  fs.writeFileSync(agentsToml(core), tomlEntry('talker', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'talker', hash: ownerOk(core, { op: 'acp_agent_status', name: 'talker' }).view.hash });
  const id = ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['talker'], model: null, effort: null, resume: null } }).session.id as string;
  const state = () => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state;
  await expect.poll(state).toBe('running');
  await app.goto('/');
  await app.locator(`.tab[data-tab="${id}"]`).click();
  const box = app.locator('.cbox textarea');
  await expect(box).toHaveAttribute('placeholder', 'Ask anything. @ files & apps, # sessions');
  const line = 'claude mcp add github -- npx -y @modelcontextprotocol/server-github';
  await box.evaluate((el, text) => {
    const data = new DataTransfer();
    data.setData('text/plain', text);
    el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  }, line);
  await box.fill(line);
  await expect(box).toHaveValue(line);
  await expect(app.locator('.mcp-offer')).toHaveCount(0);
  expect(state()).toBe('running');
});

test('acp_placeholder: every language names @ and # as the full placeholder does, and neither / nor !', () => {
  for (const [lang, table] of Object.entries(TABLES as unknown as Record<string, Record<string, string>>)) {
    const acp = table['composer.placeholderAcp'];
    expect(acp, lang).toMatch(/@.+#/);
    expect(acp, lang).not.toMatch(/[/!！]/);
    expect(table['composer.placeholder'].startsWith(acp), lang).toBe(true);
  }
  expect(EN['composer.placeholder']).toBe('Ask anything. @ files & apps, # sessions, / commands & skills, ! bash');
});
