// Ticket 352: with no agent session the Browser icon draws the user's own browser in its bar's sidebar, over the widget open
// there. Both icons were lit, and pressing the covered widget's icon closed the sidebar and the browser with it.
import { expect, openWindow, test } from './fixtures';
import { sidebar } from './d5b';

test('browser_over_widget: only the shown one is lit, and the covered widget\'s icon brings it back', async ({ app, core }) => {
  await openWindow(app, {}, core);
  const diff = app.locator('#icon-diff');
  const browser = app.locator('#icon-browser');
  if ((await diff.getAttribute('aria-pressed')) !== 'true') await diff.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');

  await browser.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'browser');
  await expect(browser).toHaveAttribute('aria-pressed', 'true');
  await expect(diff).toHaveAttribute('aria-pressed', 'false'); // covered, so not lit

  // The covered widget's icon shows it again; it used to close the sidebar.
  await diff.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(diff).toHaveAttribute('aria-pressed', 'true');
  await expect(browser).toHaveAttribute('aria-pressed', 'false');

  // Browser pressed twice: the widget under it is back, lit.
  await browser.click();
  await browser.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(diff).toHaveAttribute('aria-pressed', 'true');
});

test('browser_over_widget: diff.open (prefix G) reveals Diff when covered by Browser', async ({ app, core }) => {
  await openWindow(app, {}, core);
  const diff = app.locator('#icon-diff');
  const browser = app.locator('#icon-browser');
  if ((await diff.getAttribute('aria-pressed')) !== 'true') await diff.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');

  await browser.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'browser');
  await expect(browser).toHaveAttribute('aria-pressed', 'true');

  await app.keyboard.press('Control+Space');
  await app.keyboard.press('KeyG');
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(diff).toHaveAttribute('aria-pressed', 'true');
  await expect(browser).toHaveAttribute('aria-pressed', 'false');
});

test('browser_over_widget: artifacts.toggle (prefix M) reveals Artifacts instead of closing both', async ({ app, core }) => {
  await openWindow(app, {}, core);
  const artifacts = app.locator('#icon-artifacts');
  const browser = app.locator('#icon-browser');
  if ((await artifacts.getAttribute('aria-pressed')) !== 'true') await artifacts.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'artifacts');

  await browser.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'browser');
  await expect(browser).toHaveAttribute('aria-pressed', 'true');

  await app.keyboard.press('Control+Space');
  await app.keyboard.press('KeyM');
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'artifacts');
  await expect(artifacts).toHaveAttribute('aria-pressed', 'true');
  await expect(browser).toHaveAttribute('aria-pressed', 'false');
});

test('browser_over_widget: folded narrow sidebar reveals covered widget instead of unfolding Browser', async ({ app, core }) => {
  core.shell(core.project('demo'), 'sh1');
  await app.setViewportSize({ width: 1280, height: 800 });
  await openWindow(app, {}, core);
  const diff = app.locator('#icon-diff');
  const browser = app.locator('#icon-browser');
  if ((await diff.getAttribute('aria-pressed')) !== 'true') await diff.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');

  await browser.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'browser');

  // Make the left sidebar the newest panel so narrowing folds the right sidebar (oldest-shown-first).
  // It is shown beside Browser (a wide Diff may have folded it a moment before), then closed and opened again.
  const tree = app.locator('#icon-tree');
  const makeNewest = async () => {
    await expect(sidebar(app, 'left')).toBeVisible();
    await tree.click();
    await expect(sidebar(app, 'left')).toHaveCount(0);
    await tree.click();
    await expect(sidebar(app, 'left')).toBeVisible();
  };
  await makeNewest();

  // Narrow the window so the right sidebar folds (left sidebar + terminal leave < MAIN_MIN_COLS).
  await app.setViewportSize({ width: 640, height: 600 });
  await expect(sidebar(app, 'right')).toBeHidden();

  // Clicking the covered widget's icon unfolds it directly instead of unfolding Browser.
  await diff.click();
  await expect(sidebar(app, 'right')).toBeVisible();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(diff).toHaveAttribute('aria-pressed', 'true');
  await expect(browser).toHaveAttribute('aria-pressed', 'false');

  // Same for a widget command (prefix M on Artifacts) when folded under Browser.
  await app.setViewportSize({ width: 1280, height: 800 });
  const artifacts = app.locator('#icon-artifacts');
  await artifacts.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'artifacts');
  await browser.click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'browser');
  await makeNewest();

  await app.setViewportSize({ width: 640, height: 600 });
  await expect(sidebar(app, 'right')).toBeHidden();

  await app.keyboard.press('Control+Space');
  await app.keyboard.press('KeyM');
  await expect(sidebar(app, 'right')).toBeVisible();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'artifacts');
  await expect(artifacts).toHaveAttribute('aria-pressed', 'true');
  await expect(browser).toHaveAttribute('aria-pressed', 'false');
});
