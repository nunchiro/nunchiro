// The one rule for the names of projects in a list (tree/projectNames.ts). No page and no core.
import { expect, test } from '@playwright/test';
import { distinctNames } from '../src/tree/projectNames';

/** The names a list shows for `names` (path to name), with `special` in the same list. */
const shown = (names: Record<string, string>, special: string[] = []) => Object.keys(names).map(distinctNames((p) => names[p] ?? p, Object.keys(names), special));
/** A list joins spaces, and two names that differ only in capital letters read as one. */
const seen = (label: string) => label.trim().replace(/\s+/g, ' ').toLowerCase();

test('distinct_names_path: a name that is not unique has its full path beside it, one that is unique stands alone', () => {
  expect(shown({ '/w/alpha': 'Docs', '/w/beta': 'docs', '/x/app': 'app', '/y/app': 'app', '/w/one': 'One' })).toEqual(['Docs · /w/alpha', 'docs · /w/beta', 'app · /x/app', 'app · /y/app', 'One']);
});

test('distinct_names_finished: a name that reads as a finished label of another project gets its path too', () => {
  expect(shown({ '/w/app': 'Docs', '/x/app': 'Docs', '/w/third': 'Docs · /w/app' })).toEqual(['Docs · /w/app', 'Docs · /x/app', 'Docs · /w/app · /w/third']);
});

test('distinct_names_spaces: names are compared as a list shows them', () => {
  expect(shown({ '/w/a': 'All  projects', '/w/b': ' My\tnotes ', '/w/c': 'my notes' }, ['All projects'])).toEqual(['All  projects · /w/a', ' My\tnotes  · /w/b', 'my notes · /w/c']);
});

test('distinct_names_gone: a project outside the list keeps its path, and no name reads as such a path', () => {
  const nameOf = distinctNames((p) => (p === '/w/a' ? '/b/app' : p.split('/').pop()!), ['/w/a'], []);
  expect(['/a/app', '/b/app', '/w/a'].map(nameOf)).toEqual(['/a/app', '/b/app', '/b/app · /w/a']);
});

test('distinct_names_always: all finished labels are different, also for paths that a list shows alike', () => {
  const names = { '/w/App': 'x', '/w/app': 'X', '/w/a  b': 'y', '/w/a b': 'y', '/b': 'n · /a', '/a · /b': 'n', '/c': 'n', '/d': 'n · /a' };
  const labels = shown(names, ['x · /w/app']).map(seen);
  expect(new Set([...labels, 'x · /w/app']).size).toBe(labels.length + 1);
});
