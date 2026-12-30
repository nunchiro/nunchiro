// Every button that answers a question goes through once() (web/src/once.ts), so a double click on the button that asks
// never confirms. No page and no core: the source is read. A new question belongs in this list.
import { expect, test } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const CONFIRMS: Record<string, string[]> = {
  'NewSession.tsx': ['once(onStop)'],
  'chrome/StatusBar.tsx': ['once(() => update.install(update.ask > 0))'],
  'features/about.tsx': ['once(() => install.install(true))'],
  'bots/BotDetails.tsx': ['once(confirm)'],
  'bots/BotMemory.tsx': ["once(() => ask({ do: 'forget'"],
  'diff/GitPush.tsx': ['once(go)'],
  'features/extensions.tsx': ['once(() => void during(i.id, remove(i.id)))'],
  'features/notes.tsx': ["once(() => act({ operation: 'remove'"],
  'features/plugins.tsx': ["once(() => act({ do: 'remove'"],
  'pr/PrView.tsx': ['once(go)'],
  'schedule/SchedulesView.tsx': ["once(() => act({ op: 'schedule_remove'"],
  'schedule/TriggersSection.tsx': ["once(() => act({ do: 'remove'"],
  'settings/accounts/AccountsPage.tsx': ['once(onLeftovers)', 'once(onLogout)', 'once(onConfirm)'],
  'settings/accounts/sections.tsx': ['once(onRemove)'],
  'settings/approvals/SavedSignIns.tsx': ["once(() => (sure ? drop('hands_vault_wipe')"],
  'settings/git/Providers.tsx': ['once(() => (setAsk(null), providerTab('],
  'settings/machines/LinkModal.tsx': ['once(doUnlink)'],
  'settings/machines/MachinesPage.tsx': ['once(onConfirm)'],
  'usage/CodexResets.tsx': ['once(onUse)'],
};

test('confirm_once: the button that answers a question ignores the second click of a double click', () => {
  const missing = Object.entries(CONFIRMS).flatMap(([f, needles]) => {
    const text = readFileSync(fileURLToPath(new URL(`../src/${f}`, import.meta.url)), 'utf8');
    return needles.filter((n) => !text.includes(`onClick={${n}`)).map((n) => `${f}: ${n}`);
  });
  expect(missing).toEqual([]);
});

test('confirm_once_presses: one click, a key and a screen reader press pass; the second and third click do not', async () => {
  const { once } = await import('../src/once');
  const ran: number[] = [];
  for (const detail of [0, 1, 2, 3]) once(() => ran.push(detail))({ detail });
  expect(ran).toEqual([0, 1]);
});
