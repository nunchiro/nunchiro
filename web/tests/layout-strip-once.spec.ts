// Legacy `waiting` widget above the composer migrates cleanly to `needs_you` and stays in place
// (the old one-time strip-removed notice and drop migration are retired). Pure: no page.
import { expect, test } from '@playwright/test';
import { LayoutStore, count } from '../src/layout/store';
import { type Layout } from '../src/layout/model';

const withLegacyWaiting = (): Layout => ({
  version: 1,
  root: {
    id: 'main',
    split: 'column',
    children: [
      { id: 'terminal', widgets: ['terminal'] },
      { id: 'waiting', widgets: ['waiting'] },
      { id: 'composer', widgets: ['composer'] },
    ],
  },
});

test('legacy_waiting_above_composer_migrates_to_needs_you_without_dropping_or_writing', () => {
  let writes = 0;
  const s = new LayoutStore(async () => void writes++);
  s.fromFile({ layout: withLegacyWaiting(), error: null });
  expect(writes).toBe(0);
  expect(s.notice).toBe('');
  expect(count(s.saved, 'needs_you')).toBe(1);
});

test('default_layout_loads_cleanly_without_strip_notice', () => {
  let writes = 0;
  const s = new LayoutStore(async () => void writes++);
  s.fromFile({ layout: null, error: null });
  expect(writes).toBe(0);
  expect(s.notice).toBe('');
});
