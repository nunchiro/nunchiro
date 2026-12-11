// Every card says what its asking session read from outside first ("after reading: web") as calm metadata: a plain mail,
// web or tool read is never painted as a warning. Page-free: it reads the window's source and styles only.
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const SRC = fileURLToPath(new URL('../src', import.meta.url));
const read = (f: string) => fs.readFileSync(path.join(SRC, f), 'utf8');
const walk = (dir: string): string[] => fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(path.join(dir, e.name)) : [path.join(dir, e.name)]));

test('after_reading_is_calm_on_every_card: the line is on the permission, Step, Lease, hand-off and owner cards, never in a warning colour', () => {
  // The session's permission card, the Step, Lease and hand-off cards, and every other owner card (`read` in Decisions).
  for (const f of ['chat/DecisionCard.tsx', 'decisions/StepCard.tsx', 'decisions/DecisionsWidget.tsx']) expect(read(f), f).toContain('<AfterReading d={d} t={t} />');
  const rules = walk(SRC)
    .filter((f) => f.endsWith('.css'))
    .flatMap((f) => [...fs.readFileSync(f, 'utf8').matchAll(/([^{}]*\.dc-after[^{}]*)\{([^}]*)\}/g)].map((m) => ({ file: path.relative(SRC, f), body: m[2] })));
  expect(rules.length, 'the .dc-after rule moved').toBeGreaterThan(0);
  for (const { file, body } of rules) expect(body, file).not.toMatch(/--bad|--warn|--error|--danger|\bred\b|#f00/);
  expect(rules.map((r) => r.body).join('')).toContain('color: var(--muted)');
  // A device reads the same calm line from the core's projection (queue/view.rs `AskView::taint`).
  expect(read('types.ts')).toMatch(/taint\?: 'tool' \| 'web' \| 'mail';/);
});
