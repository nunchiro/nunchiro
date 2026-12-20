import fs from 'node:fs';
import path from 'node:path';
import { expect, nunchiro, test } from './fixtures';
import { repo } from './leader-990';

test('agent start --skills projects only named bundles and refuses unknown or reserved names', async ({ core }) => {
  const project = repo(core, 'library');
  for (const name of ['inspect', 'docs', 'other']) {
    const folder = path.join(project, '.claude/skills', name);
    fs.mkdirSync(folder, { recursive: true });
    fs.writeFileSync(path.join(folder, 'SKILL.md'), 'Read ' + name);
  }
  const start = (names: string) =>
    nunchiro(core.env, ['agent', 'start', 'reader', '--kind', 'claude', '--project', project, '--skills', names]);
  expect(() => start('nunchiro')).toThrow(/skill_scope_invalid/);
  expect(() => start('unknown')).toThrow(/skill_scope_invalid/);
  const { session } = JSON.parse(start('inspect,docs'));
  const mounted = path.join(core.home, 'seat-skills', session.id, 'skills');
  expect(fs.readdirSync(mounted).sort()).toEqual(['docs', 'inspect']);
  expect(fs.readFileSync(path.join(mounted, 'inspect/SKILL.md'), 'utf8')).toBe('Read inspect');
});
