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
  // The Outbox and night-tidy cards say it themselves, so they show it once in Decisions and once docked in the composer.
  for (const f of ['chat/DecisionCard.tsx', 'decisions/StepCard.tsx', 'decisions/DecisionsWidget.tsx', 'lead/OutboxCard.tsx', 'bots/NightTidyCard.tsx'])
    expect(read(f), f).toContain('<AfterReading d={d} t={t} />');
  const widget = read('decisions/DecisionsWidget.tsx');
  for (const card of ['OutboxCard', 'NightTidyCard']) expect(widget, `${card} is wrapped in read() too: the line would show twice`).not.toMatch(new RegExp(`read\\(\\s*d,\\s*<${card}\\b`));
  const css = (sel: string) =>
    walk(SRC)
      .filter((f) => f.endsWith('.css'))
      .flatMap((f) => [...fs.readFileSync(f, 'utf8').matchAll(new RegExp(`([^{}]*\\${sel}\\b[^{}]*)\\{([^}]*)\\}`, 'g'))].map((m) => ({ file: path.relative(SRC, f), body: m[2] })));
  const rules = css('.dc-after');
  expect(rules.length, 'the .dc-after rule moved').toBeGreaterThan(0);
  // A skill diff's "read outside content" line is the same fact: muted too, never the error colour or a deleted line's red.
  for (const { file, body } of [...rules, ...css('.sd-outside')]) expect(body, file).not.toMatch(/--bad|--warn|--error|--danger|--diff-del|\bred\b|#f00/);
  expect(rules.map((r) => r.body).join('')).toContain('color: var(--muted)');
  // A device reads the same calm line from the core's projection (queue/view.rs `AskView::taint`).
  expect(read('types.ts')).toMatch(/taint\?: 'tool' \| 'web' \| 'mail';/);
});

test('after_reading_takes_the_owners_deliberate_yes: the strip has no Y key for a rule change and a tainted install starts unchecked', () => {
  // The strip's rule-change asks (turn on agent answers, the lead's accounts) say what was read, and their yes is a click.
  const strip = read('queue/Strip.tsx');
  expect(strip).toContain('<AfterReading d={d} t={t} />');
  expect(strip).toContain('a.code && a.code === e.code');
  const answer = read('queue/answer.ts');
  const rule = answer.slice(answer.indexOf("d.owner?.type === 'permission_answers'"));
  const line = rule.slice(0, rule.indexOf('\n', rule.indexOf('return')));
  expect(line, 'the rule-change yes keeps its Y key after outside content').toContain("code: d.after_reading ? '' : 'KeyY'");
  // A skill diff says it once: its own banner only when the card has no after-reading line.
  expect(read('decisions/SkillDiffCard.tsx')).toContain('outside && !d.after_reading');
  // Every part of a tainted install starts unchecked; a clean card keeps the core's defaults.
  expect(read('decisions/InstallCard.tsx')).toContain('!d.after_reading && p.checked');
});
