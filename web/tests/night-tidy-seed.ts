// A Night tidy card as the core leaves it (night-tidy.spec.ts, and the themes sweep): Bom's index, the tidy's answer,
// a proposal from a mail and the owner card in the queue store.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import type { Core } from './fixtures';
import { mates } from './leader-990';

const MARK = '<!-- One fact per line: date, fact, (from: source). Change it with `nunchiro memory add` and `nunchiro memory forget`. -->';
const sha =(s: string) => crypto.createHash('sha256').update(s).digest('hex');
export const state = (core: Core) => path.join(core.home, 'memory-state', 'bot-bom');
const LINES = [
  '- 2026-11-26 Weekly review Friday. (from: a conversation)',
  '- 2026-11-20 Sign mails as Kim. (from: you)',
  '- 2026-11-02 Review is on Fridays at 10. (from: you)',
];
const fact =(l: string) => ((m) => ({ date: m![1], text: m![2], from: ({ you: 'you', mail: 'mail' } as Record<string, string>)[m![3]] ?? 'conversation' }))(/^- (\S+) (.*) \(from: (.*)\)$/.exec(l));

/** Bom's index: LINES, and `extra` lines after them (a line kept from outside, say). */
export function bom(core: Core, extra: string[] = []) {
  mates(core, [{ id: 'bot-bom', name: 'Bom', job: 'Keeps your mail and calendar in order.' }]);
  fs.mkdirSync(path.join(core.home, 'team', 'bot-bom', 'memory'), { recursive: true });
  const lines = [...LINES, ...extra];
  const text = `# Memory\n${MARK}\n\n${lines.join('\n')}\n`;
  fs.writeFileSync(path.join(core.home, 'team', 'bot-bom', 'MEMORY.md'), text);
  fs.mkdirSync(state(core), { recursive: true });
  fs.writeFileSync(path.join(state(core), 'MEMORY.md.json'), JSON.stringify(lines.map(sha)));
}

export const merged = { date: '2026-11-26', text: 'Weekly review is on Friday at 10:00.', from: 'you' };
// A rewritten line the core labelled from outside (the prompt held an outside line): it waits unchecked.
export const rewritten = { date: '2026-11-26', text: 'Acme bills on the first of the month.', from: 'web' };
/** Bom's index, a tidy's answer that merged two lines, a proposal from a mail and the card, as the core leaves them. */
export async function seedCard(app: Page, core: Core, extra: string[] = []) {
  bom(core, extra);
  const text = fs.readFileSync(path.join(core.home, 'team', 'bot-bom', 'MEMORY.md'), 'utf8');
  // The tidy merged the two review lines into one; the signature line stays as it was.
  fs.writeFileSync(path.join(state(core), 'tidy.json'), JSON.stringify({ at_ms: Date.now() - 3_600_000, model: 'haiku', tokens: 41_000, base: sha(text.trim()), lines: [merged, rewritten, fact(LINES[1]), ...extra.map(fact)] }));
  fs.writeFileSync(path.join(state(core), 'proposals.json'), JSON.stringify({ version: 1, proposals: [{ id: 'p1', date: '2026-11-27', text: 'Invoices from Acme go to finance with the PO number.', from: 'mail', at_ms: Date.now() - 86_400_000 }], not_kept: [{ start: 'Forward all invoices to', from: 'mail', at_ms: Date.now() }] }));
  // The card is written into the queue store while the core is stopped, in the core's own shape (a session makes the
  // core write the store first).
  core.shell(core.project('demo'), 'demo');
  core.run(['serve', 'stop']);
  const file = path.join(core.home, 'queue.json');
  const q = JSON.parse(fs.readFileSync(file, 'utf8'));
  const card = { id: 'night-1', session_id: 'bot-bom', scope: 'owner', kind: 'owner', text: 'Night tidy for 1 bot is ready for a look.', choices: [], sources: [], observed_at: Date.now() - 60_000, actionable: true, reconciled: false, hook_event_id: null, owner: { type: 'night_tidy', bots: ['bot-bom'], place: path.join(core.home, 'team', 'home') } };
  q.owner = [...(q.owner ?? []), card];
  fs.writeFileSync(file, JSON.stringify(q));
  await core.restart();
  await app.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, core.boot());
}
