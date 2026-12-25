// Page-free checks of the closed "Sessions you start" row: a value stored for the project is always named, also one that
// the open rows cannot show.
import { expect, test } from '@playwright/test';
import { makeT } from '../src/i18n';
import { en as agents } from '../src/i18n/areas/agents';
import { en as mainWindow } from '../src/i18n/areas/main-window';
import { en as modes } from '../src/i18n/areas/mode-list';
import { en as page } from '../src/i18n/areas/projects-page';
import { en as providers } from '../src/i18n/areas/providers';
import { NEW_DEFAULTS } from '../src/settings/agents/newDefaults';
import { sessionsSummary } from '../src/settings/agents/sessionsSummary';

const t = makeT('en', 'en', { en: { ...agents, ...mainWindow, ...modes, ...page, ...providers } } as never) as never;
const P = '/p/demo';
const SAME = 'Same as all projects';
const UNREAD = 'Saved values could not be read';
type Over = Partial<Omit<Parameters<typeof sessionsSummary>[1], 'raw'>>;
const words = (raw: unknown, over: Over = {}) => sessionsSummary(t, { read: 'ok', project: P, agentsOff: [], modelsOff: {}, custom: {}, ...over, raw });
const here = (d: unknown, over?: Over, all: unknown = {}) => words({ all, projects: { [P]: d } }, over);

test('sessions_summary_same: only a project with nothing stored is the same as all projects', () => {
  expect(NEW_DEFAULTS).toBe('agents.new_session_defaults');
  for (const raw of [undefined, { all: {}, projects: {} }, { all: { claude: { model: 'opus' } }, projects: { '/p/other': { claude: { model: 'haiku' } } } }]) expect(words(raw)).toBe(SAME);
  // What a reset leaves behind.
  for (const d of [{}, { claude: {} }, { claude: { model: undefined, effort: undefined }, permission: undefined }, { claude: { model: null, effort: '' } }]) expect(here(d)).toBe(SAME);
});

test('sessions_summary_names_what_differs', () => {
  expect(here({ claude: { model: 'opus', effort: 'medium' } })).toBe('Claude: Opus · medium');
  expect(here({ claude: { effort: 'high' } })).toBe('Claude: Effort high');
  expect(here({ claude: { model: 'owner-1', effort: 'low' }, codex: { model: 'gpt-x', effort: 'xhigh' } })).toBe('Claude: owner-1 · low, Codex: gpt-x · xHigh');
  expect(here({ claude: { model: 'owner-1' } }, { custom: { claude: [{ id: 'owner-1', name: 'My model' }] } })).toBe('Claude: My model');
});

test('sessions_summary_names_a_value_equal_to_all_projects', () => {
  expect(here({ claude: { model: 'owner-1', effort: 'low' } }, {}, { claude: { model: 'owner-1', effort: 'low' } })).toBe('Claude: owner-1 · low');
});

test('sessions_summary_names_what_the_rows_do_not_offer: an unknown model or effort, a model and an agent that are off, an old permission', () => {
  expect(here({ claude: { model: 'claude-gone-1', effort: 'persistent' } })).toBe('Claude: claude-gone-1 · persistent');
  expect(here({ claude: { model: 'owner-1' } }, { modelsOff: { claude: ['owner-1'] } })).toBe('Claude: owner-1 (off)');
  expect(here({ codex: { model: 'gpt-x' } }, { agentsOff: ['codex'] })).toBe('Codex (off): gpt-x');
  expect(here({ permission: 'plan' })).toBe('Claude: Default permissions Plan');
  expect(here({ permission: 'default' }, {}, { permission: 'plan' })).toBe('Claude: Default permissions Manual');
});

test('sessions_summary_says_a_value_cannot_be_read: a stored value that the window drops is no "same"', () => {
  for (const d of [{ claude: { model: '-bad name' } }, { claude: { effort: 5 } }, { claude: 'opus' }, 'opus', ['opus'], { gemini: { model: 'x' } }, { permission: 'root' }]) expect(here(d), JSON.stringify(d)).toBe(UNREAD);
  for (const raw of ['x', 5, ['x'], { projects: 'x' }, { projects: ['x'] }]) expect(words(raw), JSON.stringify(raw)).toBe(UNREAD);
  expect(here({ claude: { model: 'owner-1' }, codex: { model: '-bad' } })).toBe(`Claude: owner-1, ${UNREAD}`);
});

test('sessions_summary_waits_for_the_read: no "same" before the values are read or after the read failed', () => {
  expect(words(undefined, { read: 'loading' })).toBe('Loading…');
  expect(words(undefined, { read: 'failed' })).toBe(UNREAD);
  // Set after the failed read: this value is in force.
  expect(here({ claude: { model: 'owner-1' } }, { read: 'failed' })).toBe('Claude: owner-1');
});
