// A board with a needs-decision column fed by a file source, its flagged cards, and a card in the strip
// (board-queue.spec.ts, and the themes sweep).
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import type { Core } from './fixtures';

/** board.toml with a needs-decision column and one file source, `roadmap`, at <home>/cards.json. */
export function board(core: Core) {
  const toml = `version = 1
[[columns]]
id = 'working'
title = 'Working'
states = ['working']
[[columns]]
id = 'ask'
title = 'Needs decision'
needs_decision = true
states = ['needs_decision']
[sources]
version = 1
[[sources.entries]]
name = 'roadmap'
kind = 'file'
path = ${JSON.stringify(path.join(core.home, 'cards.json'))}
`;
  fs.writeFileSync(path.join(core.home, 'board.toml'), toml);
  cards(core, []);
}
export function cards(core: Core, list: object[]) {
  const tmp = path.join(core.home, 'cards.tmp');
  fs.writeFileSync(tmp, JSON.stringify({ cards: list }));
  fs.renameSync(tmp, path.join(core.home, 'cards.json'));
}
export const flag = (id: string, question: string, extra: object = {}) => ({ id, title: `Card ${id}`, updated_at: 1, needs_decision: { question }, ...extra });
export const card = (page: Page, id: string) => page.locator(`.qcard[data-kind="board"][data-item="${id}"]`);
