import fs from 'node:fs';
import path from 'node:path';
import { defaultView } from '../src/board/views';
import { cleanBars, defaultBars } from '../src/layout/bars';
import { withoutRetired, type Node } from '../src/layout/model';
import { cleanPresets } from '../src/layout/presets';
import { parse as parseSplits } from '../src/split/store';
import { expect, openWindow, test } from './fixtures';
import { busyShell } from './fixtures/board/coord';

test('Activity links preserve the saved List view', async ({ app, core }) => {
  busyShell(core, core.project('orchard'), 'Orchard work');
  await app.addInitScript((view) => localStorage.setItem('nunchiro.board.view.centre', JSON.stringify(view)), { ...defaultView('centre'), density: 'list' });
  await openWindow(app, {}, core);
  const board = app.locator('.board.bnarrow');
  const activity = board.getByRole('region', { name: 'Activity' });
  await app.keyboard.press('Meta+KeyK');
  await app.locator('#palette-list [data-command="digest.open"]').click();
  await expect(activity).toBeVisible();
  await expect(app.locator('[data-digest-tab]')).toHaveCount(0);
  await app.keyboard.press('Escape');
  await expect(activity).toHaveCount(0);
  await expect(board.locator('.bepfoot')).toContainText('one-line list');
  expect(await app.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.board.view.centre') ?? '{}').density)).toBe('list');
});

test('saved_layout_and_bars_with_room_load_without_error: retired room widget is dropped cleanly in layout.toml, bars, presets and splits', async ({ app, core }) => {
  // Pure model / bars / presets / splits checks.
  const baseBars = defaultBars();
  const dirtyBars = {
    ...baseBars,
    right: ['team', 'room@s1', ...baseBars.right.slice(2)],
    active: { left: 'tree', right: 'room@s1' },
    nest: { '/tmp/p': ['room', 'team', 'board'], '/tmp/only': ['room'] },
    open: { '/tmp/p::room': true, '/tmp/p::board': true, '/tmp/only::room': true },
  };
  const cleanedBars = cleanBars(dirtyBars);
  expect(cleanedBars).not.toBeNull();
  expect(cleanedBars!.right).not.toContain('team');
  expect(cleanedBars!.right).not.toContain('room@s1');
  expect(cleanedBars!.active.right).toBeNull();
  expect(cleanedBars!.nest['/tmp/p']).toEqual(['board']);
  expect(cleanedBars!.nest['/tmp/only']).toBeUndefined();
  expect(cleanedBars!.open['/tmp/p::room']).toBeUndefined();

  const rootWithRoom: Node = {
    id: 'main',
    split: 'row',
    children: [
      { id: 'terminal', widgets: ['terminal', 'room'], active: 1 },
      { id: 'side-room', widgets: ['team@seat'] },
    ],
  };
  const cleanedRoot = withoutRetired(rootWithRoom);
  expect(cleanedRoot).toEqual({ id: 'terminal', widgets: ['terminal'] });

  const presets = cleanPresets([{ name: 'WithRoom', root: rootWithRoom, bars: dirtyBars }], cleanBars);
  expect(presets).not.toBeNull();
  expect(presets![0].root).toEqual({ id: 'terminal', widgets: ['terminal'] });

  expect(parseSplits({ s1: [{ id: 'sp1', side: 'right', what: 'room' }, { id: 'sp3', side: 'right', what: 'team' }, { id: 'sp2', side: 'right', what: 'diff' }] })).toEqual({
    s1: [{ id: 'sp2', side: 'right', what: 'diff' }],
  });

  // Live window load with layout.toml containing a room zone: loads cleanly with no error and no RoomPane.
  const savedToml = `version = 1

[root]
id = "main"
split = "row"

[[root.children]]
id = "terminal"
widgets = ["terminal"]

[[root.children]]
id = "room-zone"
size = 280
widgets = ["room", "team"]
`;
  fs.writeFileSync(path.join(core.home, 'layout.toml'), savedToml);
  await openWindow(app, {}, core);
  await expect(app.locator('[data-zone-id="terminal"]')).toBeVisible();
  await expect(app.locator('.roompane')).toHaveCount(0);
  await expect(app.locator('[data-zone-id="room-zone"]')).toHaveCount(0);
});
