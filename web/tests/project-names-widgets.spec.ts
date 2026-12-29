// A project that the owner renamed reads by that name on the lessons card and in the Schedules widget, never by its folder.
import { expect, openWindow, test, type Core } from './fixtures';
import { mates } from './leader-990';
import { card, FIVE, mock, openDecisions } from './lessons-seed';
import { openWidget } from './schedules-seed';
import { seed } from './tree-seed';

const NAME = 'Docs site';
function renamed(core: Core) {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  seed(core, { op: 'project_name', project: alpha, name: NAME });
  return alpha;
}

test('project_name_on_the_lessons_card', async ({ app, core }) => {
  await mock(app, renamed(core), FIVE);
  await openDecisions(app);
  await expect(card(app)).toHaveAccessibleName(`5 lessons for ${NAME}`);
});

for (const open of [false, true])
  test(`same_name_on_two_lessons_cards (${open ? 'one project has a session' : 'no project has a session'}): each card says its path`, async ({ app, core }) => {
    const [work, other] = [core.project('work/app'), core.project('other/app')];
    if (open) core.shell(work, 'a1');
    await mock(app, work, FIVE, { also: [other] });
    await openDecisions(app);
    await expect(card(app)).toHaveCount(2);
    const names = () => card(app).evaluateAll((all) => all.map((el) => el.getAttribute('aria-label')).sort());
    await expect.poll(names).toEqual([other, work].map((p) => `5 lessons for app · ${p}`).sort());
  });

test('project_name_in_the_form_of_a_schedule: over its bots, and in the list of projects', async ({ app, core }) => {
  const project = renamed(core);
  mates(core, [{ id: 'mate-inbox', name: 'Inbox', project }]);
  await openWindow(app);
  const widget = await openWidget(app);
  await widget.getByRole('button', { name: 'Add schedule', exact: true }).click();
  const form = widget.getByRole('form', { name: 'Add schedule' });
  const who = form.getByRole('combobox', { name: 'Who' });
  await expect(who.locator('optgroup')).toHaveAttribute('label', NAME);
  await who.selectOption('new');
  await expect(form.getByRole('combobox', { name: 'Project' }).locator(`option[value="${project}"]`)).toHaveText(NAME);
});

test('project_name_of_a_trigger: in its form and in its row', async ({ app, core }) => {
  const project = renamed(core);
  await openWindow(app);
  const section = (await openWidget(app)).locator('[data-triggers]');
  await section.getByRole('button', { name: 'Add trigger' }).click();
  const form = section.getByRole('form', { name: 'New trigger' });
  await expect(form.getByRole('combobox', { name: 'Project' }).locator(`option[value="${project}"]`)).toHaveText(NAME);
  await form.getByRole('combobox', { name: 'When' }).selectOption({ label: 'GitHub: checks fail on my pull request' });
  await form.getByRole('textbox', { name: 'Repository' }).fill('o/r');
  await form.getByRole('textbox', { name: 'Name' }).fill('fix checks');
  await form.getByRole('textbox', { name: 'What' }).fill('Look at the checks.');
  await form.getByRole('button', { name: 'Add', exact: true }).click();
  await expect(section.locator('[data-trigger="fix-checks"]')).toContainText(`GitHub · o/r · ${NAME}`);
});

test('same_name_in_the_forms: each project says its path, and a form starts on the project it started on before', async ({ app, core }) => {
  const [alpha, beta] = [core.project('alpha'), core.project('beta')];
  for (const p of [alpha, beta]) core.shell(p, 's');
  seed(core, { op: 'project_name', project: alpha, name: 'Zebra' }, { op: 'project_name', project: beta, name: 'Apple' });
  await openWindow(app);
  const widget = await openWidget(app);
  await widget.getByRole('button', { name: 'Add schedule', exact: true }).click();
  const schedule = widget.getByRole('form', { name: 'Add schedule' }).getByRole('combobox', { name: 'Project' });
  await expect(schedule).toHaveValue(alpha); // by folder, not by name
  const section = widget.locator('[data-triggers]');
  await section.getByRole('button', { name: 'Add trigger' }).click();
  const trigger = section.getByRole('form', { name: 'New trigger' }).getByRole('combobox', { name: 'Project' });
  await expect(trigger).toHaveValue(alpha);
  seed(core, { op: 'project_name', project: alpha, name: 'Docs' }, { op: 'project_name', project: beta, name: 'docs' });
  await app.reload();
  const again = await openWidget(app);
  await again.getByRole('button', { name: 'Add schedule', exact: true }).click();
  const options = again.getByRole('form', { name: 'Add schedule' }).getByRole('combobox', { name: 'Project' });
  await expect(options.locator(`option[value="${alpha}"]`)).toHaveText(`Docs · ${alpha}`);
  await expect(options.locator(`option[value="${beta}"]`)).toHaveText(`docs · ${beta}`);
});
