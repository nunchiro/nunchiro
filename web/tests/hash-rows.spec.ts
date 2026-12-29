// The rows of the "#" list follow the locked format of the other session rows: the face of a Lead or the logo of the agent, the
// name, the project, then the time and the mark of the state.
import { expect, test } from './fixtures';
import { permission, setup, shot } from './side-chat';

const MIN = 60_000;
const at = (over: object) => ({ waiting: false, failed: false, working: false, stale: false, last_activity: Date.now() - 42 * MIN, ...over });

test('hash_rows: each session shows its time and mark, and a Lead its face', async ({ app, core }) => {
  const project = core.project('agents');
  const add = (label: string) => core.agent(project, label, 'never-created').id;
  const [lead, kid, waits, two, fails, own] = ['a-lead', 'a-kid', 'a-waits', 'a-two', 'a-fails', 'a-own'].map(add);
  const { st, sview } = await setup(app, core, 1280);
  st.kinds = {
    [lead]: { attention: at({}) },
    [own]: { attention: at({}), children: { running: 1, needs_you: 0, failed: 0 } }, // its workers are subagents of its own
    [kid]: { parent: lead, attention: at({ working: true, working_since: Date.now() - 134 * MIN - 5000 }) },
    [fails]: { attention: at({ failed: true, last_activity: Date.now() - 27 * MIN - 5000 }) },
  };
  const ask = (id: string, item: string) => ({ ...permission(id, item), observed_at: Date.now() - 12 * MIN - 5000 });
  st.items = { [waits]: [ask(waits, 'w1')], [two]: [ask(two, 't1'), ask(two, 't2')] };
  st.push();
  const box = sview.locator('.composer textarea:not(.hoff-edit)');
  await box.click();
  await box.pressSequentially('#a-');
  const row = (name: string) => sview.locator('.composer-menu').getByRole('option', { name: new RegExp(`\\b${name}\\b`) });
  await expect(row('a-kid')).toBeVisible();
  await shot(app, 'hash-rows');
  for (const [name, mark, time] of [
    ['a-lead', 'idle', '42m'],
    ['a-kid', 'work', '2:14'],
    ['a-waits', 'need', '12m'],
    ['a-two', 'need', '2'],
    ['a-fails', 'fail', '27m'],
  ] as const) {
    await expect(row(name).locator('.rslot'), name).toHaveAttribute('data-mark', mark);
    await expect(row(name).locator('.rslot-t'), name).toHaveText(time);
  }
  // Only the two Leads have a face; the others keep the logo of their agent.
  await expect(row('a-lead').locator('.face')).toHaveCount(1);
  await expect(row('a-own').locator('.face')).toHaveCount(1);
  await expect(sview.locator('.composer-menu .face')).toHaveCount(2);
  // The face speaks no state of its own: the slot says it.
  await expect(row('a-lead').getByRole('img', { name: /a-lead/ })).toHaveCount(0);
  // The words for the state are in the name of the row, not only in its colour.
  await expect(row('a-waits')).toHaveAccessibleName(/12m/);
});

test('hash_rows_narrow: in a narrow side chat a long name is cut on its line, and the time and mark stay whole', async ({ app, core }) => {
  const id = core.agent(core.project('agents'), 'a very long name of a session that has no end', 'never-created').id;
  const { st, split } = await setup(app, core);
  st.items = { [id]: [{ ...permission(id, 'w1'), observed_at: Date.now() - 12 * MIN - 5000 }] };
  st.push();
  const box = split.locator('.composer textarea:not(.hoff-edit)');
  await box.click();
  await box.pressSequentially('#very'); // a space closes the list
  const row = split.locator('.composer-menu').getByRole('option', { name: /a very long name/ });
  await expect(row.locator('.rslot-t')).toHaveText('12m');
  await shot(app, 'hash-narrow');
  const [r, slot] = await Promise.all([row, row.locator('.rslot')].map(async (l) => (await l.boundingBox())!));
  expect(slot.x + slot.width).toBeLessThanOrEqual(r.x + r.width);
  expect(r.height).toBeLessThan(40); // one line
  expect((await row.locator('.agent-logo').boundingBox())!.width).toBeGreaterThanOrEqual(14); // the logo is not squeezed for the name
  expect(await split.locator('.composer-menu [role="listbox"]').evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
});
