// Page-free checks of the owner card kinds and the plain-error table: they read the API schema, the window's source and
// its tables, and open no page and start no core, so the gate's lint job runs them on every pull request
// (.github/scripts/page-free.txt). card-fidelity.spec.ts drives the same rows (card-fidelity-rows.ts) with a real core.
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { cardPlan } from '../src/chat/pending';
import { makeT, mergeAreas, type Lang } from '../src/i18n';
import * as errors from '../src/i18n/areas/errors';
import * as errorsCore from '../src/i18n/areas/errors-core';
import * as errorsGaps from '../src/i18n/areas/errors-gaps';
import * as errorsGroups from '../src/i18n/areas/errors-groups';
import * as kit from '../src/i18n/areas/settings-kit';
import * as dialog from '../src/i18n/areas/dialog';
import * as about from '../src/i18n/areas/settings-about';
import * as exitWidgets from '../src/i18n/areas/exit-widgets';
import * as tree from '../src/i18n/areas/tree';
import * as providersManage from '../src/i18n/areas/providers-manage';
import * as agents from '../src/i18n/areas/agents';
import * as leftovers from '../src/i18n/areas/english-leftovers';
import * as own from '../src/i18n/areas/own-sentences';
import * as koreanA11y from '../src/i18n/areas/korean-a11y';
import * as machines from '../src/i18n/areas/machines'; // machines.linkBad
import * as machinesAccess from '../src/i18n/areas/machines-access'; // machinesAccess.err.*: remote folders refusals
import * as leader from '../src/i18n/areas/leader'; // lead.freshStuck and lead.freshStuckHanded
import * as projectNotes from '../src/i18n/areas/project-notes'; // pnotes.err.*: the project notes' refusals
import * as turnover from '../src/i18n/areas/turnover'; // turnover.err.*: the coordinator turnover's refusals
import * as leadRules from '../src/i18n/areas/lead-rules'; // lead.rules.cardChanged: the playbook card's refusal
import * as goalRun from '../src/i18n/areas/goal-run'; // goal.card.*: the goal card's refusals
import * as settings from '../src/i18n/areas/settings'; // settings.scope.err*: remote machine settings refusals
import * as skillDiff from '../src/i18n/areas/skill-diff'; // skillDiff.err.*: the skill diff card's refusals
import { setAsks } from '../src/ask/asks';
import { plan } from '../src/queue/answer';
import type { AskView } from '../src/types';
import { hasCard, rowPlan } from '../src/tree/decisions';
import { GAPS, INPUTS, LATER_MAX, ownerKinds, REPO, ROWS, YES_OFF_CARD } from './card-fidelity-rows';

const TABLES = mergeAreas({ en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} }, { errors, errorsCore, errorsGaps, errorsGroups, kit, dialog, about, exitWidgets, tree, providersManage, agents, leftovers, own });
const words = (lang: Lang) => makeT<string>(lang, lang, TABLES as never);
const ALL_LANGS: Lang[] = ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt'];

test('card_fidelity_kinds: every kind of owner card has a row, and the kinds not driven yet can only fall', () => {
  const schema = JSON.parse(fs.readFileSync(path.join(REPO, 'docs/api/nunchiro-api.schema.json'), 'utf8'));
  const kinds = (schema.$defs.OwnerAsk.oneOf as { properties: { type: { const: string } } }[]).map((o) => o.properties.type.const).sort();
  expect(Object.keys(ROWS).sort()).toEqual(kinds);
  expect(Object.values(ROWS).filter((r) => 'later' in r).length).toBeLessThanOrEqual(LATER_MAX);
  // A row driven by its own test names a test of card-fidelity.spec.ts.
  const spec = fs.readFileSync(path.join(REPO, 'web/tests/card-fidelity.spec.ts'), 'utf8');
  for (const r of Object.values(ROWS)) if ('test' in r) expect(spec).toContain(`test('${r.test}: `);
  // A gap names a case card-fidelity.spec.ts drives.
  const cases = Object.entries(ROWS).flatMap(([kind, r]) => ('seat' in r ? Object.keys(INPUTS).map((i) => `${kind}/${i}`) : []));
  for (const key of Object.keys(GAPS)) expect(cases).toContain(key);
  // A gap names at least one cause: an empty list would only say that nothing is broken.
  for (const [key, causes] of Object.entries(GAPS)) expect(causes.length, key).toBeGreaterThan(0);
});

// The answer strip, a tree row, the chat card and a key show one cut line of an item. A card kind's yes is given on its
// card, which shows all of what the yes applies. The kinds listed here keep a yes outside a card, each with why one cut
// line is enough; every other kind, and a new one, is answered on its card only.
// Receipt kinds (`loop`, `roadmap`, `tidy`, `stall`, plus failed `schedule`) leave interactive Decisions cards and
// record in Digest instead.
const RECEIPT_KINDS = ['loop', 'roadmap', 'tidy', 'stall'];
// Kinds whose strip note points to a card while the window has no card for them yet.
const NO_CARD_YET_MAX = 0; // may only fall
const NO_CARD_YET: Record<string, string> = {};
// Kinds the core projects as a reply in their conversation (an AskView with option chips and own words): the strip, a
// tree row and the chat card offer no act at all, so no Not now can close the question; their note sends the user to
// the reply in the chat (the same reply is in Decisions). The window reads this from the AskView, never from the kind.
const IN_CHAT = ['item_ask'];
// Kinds whose no is a word of its own ("It did not" frees the target of an action with an unknown result): no row offers
// it as a Not now; the note opens the card, which has both words.
const CARD_ONLY = ['effect_unknown'];
const reply = (id: string): AskView => ({ v: 1, id, shape: 'reply', tier: 'tap', title: id, bound: 'b', actions: [{ type: 'choose', index: 0, label: 'A' }, { type: 'words' }], who: { session: 's' }, kind: 'metrics only' });

test('card_fidelity_strip_kinds: every kind of owner card is answered on its card; only the listed kinds keep a yes outside it', () => {
  const t = makeT('en', 'en');
  const item = (type: string) => ({ id: type, kind: 'owner', session_id: 's', text: type, choices: [], sources: [], actionable: true, observed_at: 0, owner: { type } }) as never;
  const approves = (a: { answer: { type: string } }) => !['deny', 'deny_with'].includes(a.answer.type);
  const kinds = ownerKinds();
  // The strip and the paired phone draw plan()'s acts; a new kind with no line of its own gets no yes.
  expect(kinds.filter((type) => plan(item(type), undefined, t).acts.some(approves))).toEqual(Object.keys(YES_OFF_CARD).sort());
  expect(plan(item('a_kind_added_later'), undefined, t).acts.some(approves)).toBe(false);
  // Receipt kinds are never interactive Decisions cards.
  for (const type of RECEIPT_KINDS) expect(hasCard(item(type)), `${type}: receipt kind must not be a card`).toBe(false);
  // A kind added later that the core projects as a reply is one too: the window never lists reply kinds by name.
  const later = { ...(item('a_kind_added_later') as object), id: 'later-reply' } as never;
  setAsks([...IN_CHAT.map(reply), reply('later-reply')]);
  for (const d of [...IN_CHAT.map(item), later]) {
    expect(plan(d, undefined, t), (d as { id: string }).id).toEqual({ acts: [], terminal: [], note: t('decisions.alsoInChat') });
    expect(hasCard(d), `${(d as { id: string }).id}: shown in Decisions too`).toBe(true);
  }
  for (const type of IN_CHAT) expect(kinds, type).toContain(type);
  // An unrecognized future owner kind without a projected reply fails closed as read-only (matching UnknownOwnerCard).
  expect(plan(item('a_kind_added_later'), undefined, t)).toEqual({ acts: [], terminal: [], note: t('settings.err.version') });
  expect(rowPlan([item('a_kind_added_later')], undefined, t).allow).toBeUndefined();
  expect(rowPlan([item('a_kind_added_later')], undefined, t).deny).toBeUndefined();
  expect(cardPlan(item('a_kind_added_later'), { state: 'running' } as never, t).accept).toBeUndefined();
  for (const type of kinds) {
    if (type in YES_OFF_CARD || IN_CHAT.includes(type)) continue;
    const p = plan(item(type), undefined, t);
    // What is left is the kind's own no. No kind bounces the user with "Answer it on its card in Decisions".
    expect(p.acts.map((a) => a.answer.type), type).toEqual(CARD_ONLY.includes(type) ? [] : ['deny']);
    expect(p.note ?? '', type).not.toMatch(/in Decisions/i);
    // (Approval/setup go through the permission sheet; receipt kinds live in Digest.)
    if (!['approval', 'setup', ...RECEIPT_KINDS].includes(type)) expect(p.note, type).toBe(t('decisions.openCard'));
    // A note that asks the user to open the card needs a card there, or a known gap above.
    if (p.note === t('decisions.openCard')) expect.soft(hasCard(item(type)) || type in NO_CARD_YET, `${type}: no card`).toBe(true);
    // The tree row and the chat card read the same plan: no yes there either.
    expect(rowPlan([item(type)], undefined, t).allow, type).toBeUndefined();
    expect(cardPlan(item(type), { state: 'running' } as never, t).accept, type).toBeUndefined();
  }
  // A kind with a card keeps a yes outside it only when listed in YES_OFF_CARD (today: the core's one-time card that
  // seals the agents' browsers).
  expect(kinds.filter((type) => hasCard(item(type)) && type in YES_OFF_CARD)).toEqual(['seal_agent_browser']);
  // A known gap whose card has come: remove it from NO_CARD_YET.
  // A stale entry fails too: each is still a schema kind that the strip sends to a card it does not have.
  expect(Object.keys(NO_CARD_YET).length).toBeLessThanOrEqual(NO_CARD_YET_MAX);
  for (const type of Object.keys(NO_CARD_YET)) {
    expect(kinds, type).toContain(type);
    expect(plan(item(type), undefined, t).note, `${type}: no longer sent to its card`).toBe(t('decisions.openCard'));
    expect(hasCard(item(type)), `${type}: has a card now`).toBe(false);
  }
});

// A payment hand-off (crates/nunchiro-core/src/browser/step.rs) has no yes on any surface: the strip, a tree row and the
// chat card offer none, and its card in Decisions only closes the row; a Step's yes is held on its card, never a click.
test('card_kinds_pay_handoff_has_no_yes_anywhere', () => {
  const t = makeT('en', 'en');
  const item = { id: 'h', kind: 'owner', session_id: 's', text: 'pay', choices: [], sources: [], actionable: true, observed_at: 0, owner: { type: 'handoff', space: 's', reason: 'pay', label: 'Buy', host: 'shop.example.com' } } as never;
  expect(plan(item, undefined, t).acts.map((a) => a.answer.type)).toEqual(['deny']);
  expect(rowPlan([item], undefined, t).allow).toBeUndefined();
  expect(cardPlan(item, { state: 'running' } as never, t).accept).toBeUndefined();
  const card = fs.readFileSync(path.join(REPO, 'web/src/decisions/StepCard.tsx'), 'utf8');
  const handoff = card.slice(card.indexOf('export function HandoffCard'));
  expect(handoff).toContain('<Preview');
  expect(card).toContain("'hands_step_preview'");
  expect(handoff).not.toContain("'allow_once'");
  const step = card.slice(card.indexOf('export function StepCard'), card.indexOf('export function LeaseCard'));
  expect(step).toContain('<HoldButton');
  expect(step).not.toMatch(/className="b y"/);
});

// Ticket 551 (scorecard F9): every line of the plain-error mapping exists in all 8 languages, and the 536 list reads plainly in each.
test('errors_plain_known_all_languages: each KNOWN line has its own words and its placeholder in all 8 languages', async () => {
  const { KNOWN, explainError } = await import('../src/errors');
  const schedule = await import('../src/i18n/areas/schedule');
  const levels = await import('../src/i18n/areas/levels'); // level.customOn: the line of team.rs's custom-model refusal
  const gitActions = await import('../src/i18n/areas/git-actions'); // gitActions.err.*: the Diff panel's Push refusals
  const stepCards = await import('../src/i18n/areas/step-cards'); // step.err.*: the Step, Lease and pay cards' refusals
  const digest = await import('../src/i18n/areas/digest'); // digest.receipt.*: receipt undo refusals
  const library = await import('../src/i18n/areas/library');
  const autoAccounts = await import('../src/i18n/areas/auto-accounts'); // autoUse.*: refusals of the list "Auto may use"
  const botSkills = await import('../src/i18n/areas/bot-skills'); // bots.skills.err.*: per-bot local skill refusals
  const notes = await import('../src/i18n/areas/notes'); // notes.err.*: a refused change of a note or of a lesson that waits
  const roleSkills = await import('../src/i18n/areas/role-skills'); // roleSkills.*: refusals of the skills of a role
  const problemCauses = await import('../src/i18n/areas/problem-causes'); // problem.cause.*: an agent that is missing on another machine
  const boardRoad = await import('../src/i18n/areas/board-road'); // board.road.changed: roadmap card changed before edit
  const storageReport = await import('../src/i18n/areas/storage-report'); // storage.errFolder: the data folder cannot be read
  const unreadFiles = await import('../src/i18n/areas/unread-files'); // unread.*: a stored file that cannot be read
  const tables = mergeAreas({ en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} }, { errors, errorsCore, errorsGaps, errorsGroups, kit, dialog, about, exitWidgets, tree, providersManage, agents, schedule, levels, own, koreanA11y, machines, machinesAccess, leader, gitActions, projectNotes, turnover, leadRules, goalRun, settings, skillDiff, stepCards, digest, notes, botSkills, library, autoAccounts, roleSkills, problemCauses, boardRoad, storageReport, unreadFiles }) as unknown as Record<string, Record<string, string>>;
  expect(KNOWN.length).toBeGreaterThan(30);
  const missing: string[] = [];
  for (const lang of ALL_LANGS) {
    for (const [re, what, todo] of KNOWN) {
      const keys = [what, todo].filter((k): k is NonNullable<typeof k> => !!k);
      for (const k of keys) {
        const text = tables[lang]?.[k];
        // owner 11-21 (ticket 1035): a new line is English only until the one pass before the release (errors-core-reasons.spec.ts).
        if (!text) lang === 'en' && missing.push(`${lang} ${k}: no text`);
        else if (lang !== 'en' && text === tables.en[k] && !/^[A-Za-z0-9 .,:;'"{}()\-]*$/.test(text)) missing.push(`${lang} ${k}: English text`);
        else if (k === what) for (const g of re.source.matchAll(/\(\?<(\w+)>/g)) if (!text.includes(`{${g[1] === 'quoted' ? 'name' : g[1]}}`)) missing.push(`${lang} ${k}: no {${g[1]}}`);
      }
    }
  }
  expect(missing).toEqual([]);
  // The unknown line and its Details label are also in every language.
  for (const lang of ALL_LANGS) {
    const t = words(lang) as Parameters<typeof explainError>[0];
    const odd = explainError(t, 'exit status 3');
    expect(odd.known).toBe(false);
    expect(odd.what, lang).not.toBe('');
    expect(t('err.details'), lang).not.toBe('');
    // A known core refusal says its own line, never the raw text, in each language.
    const busy = explainError(t, 'search busy: try again in a moment');
    expect(busy, lang).toMatchObject({ known: true, details: 'search busy: try again in a moment' });
    expect(busy.what, lang).not.toContain('search busy');
    expect(busy.todo, lang).not.toBe('');
  }
});

test('Mac app settings refusals give the owner a specific next step', async () => {
  const { explainError } = await import('../src/errors');
  const { CoreRefusal } = await import('../src/api');
  const stepCards = await import('../src/i18n/areas/step-cards');
  const tables = mergeAreas({ en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} }, { stepCards });
  const t = makeT('en', 'en', tables as never);
  for (const [reason, key] of [
    ['confirm the Mac app settings first: Nunchiro could not check that they are yours', 'step.err.handsConfirm'],
    ['the Mac app settings changed since they were shown; read them again', 'step.err.handsConfirm'],
    ['this build cannot keep Mac app settings safely, so every app stays at Careful', 'step.err.handsUnavailable'],
    ['there are too many Mac app settings; remove some first', 'step.err.handsLimit'],
    ['the Mac app settings were not saved: the Keychain did not take them (locked)', 'step.err.handsKeychain'],
    ['the Mac app settings were not saved: disk full', 'step.err.handsSave'],
  ] as const) {
    const refusal = new CoreRefusal(`hands_effect_blocked: ${reason}`);
    expect(explainError(t, refusal)).toMatchObject({ known: true, what: t(key) });
  }
});
