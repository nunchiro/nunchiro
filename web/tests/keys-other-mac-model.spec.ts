// The shortcuts of a linked Mac: what may be taken from its list, and which rows the user reads before the press. The
// list is untrusted text, so each rule has a planted list that breaks it.
import { expect, test } from '@playwright/test';
import { AREA, type Bindings } from '../src/keys';
import { plan } from '../src/settings/keys/otherMac';

// Every command of the closed table that is no stem has a row on the page.
const STEMS = ['handoff', 'worktree', 'session.open', 'pane.focus', 'notify.session'];
const ORDER = Object.keys(AREA).filter((id) => !STEMS.includes(id));
const of = (copy: unknown, own: Bindings = {}, plugins: Bindings = {}, order = ORDER) => plan(copy, own, plugins, order);
const rowOf = (p: ReturnType<typeof of>, id: string) => p.rows.find((r) => r.id === id);

test('mac_keys_default_taken_away: a default key that the other set takes away is a row', () => {
  // The other Mac put New session on the key that the left sidebar has by default.
  const p = of({ 'session.new': ['Meta+KeyB'] });
  expect(p.stop).toBeNull();
  expect(rowOf(p, 'session.new')).toMatchObject({ now: ['Meta+KeyT', 'prefix KeyC'], next: ['Meta+KeyB'] });
  expect(rowOf(p, 'sidebar.left.toggle')).toMatchObject({ now: ['Meta+KeyB', 'prefix KeyB'], next: ['prefix KeyB'] });
  expect(p.rows).toHaveLength(2);
  // A plugin of this Mac that loses its key is a row too.
  const q = of({ 'session.new': ['Meta+KeyU'] }, {}, { 'plugin.p.run': ['Meta+KeyU'] });
  expect(rowOf(q, 'plugin.p.run')).toMatchObject({ now: ['Meta+KeyU'], next: [] });
});

test('mac_keys_notes: a row says whose change it is, and that an own key goes back to the default', () => {
  const p = of({ 'session.new': ['Meta+KeyY'], 'split.right': ['Alt+Meta+KeyD'] }, { 'session.new': ['Meta+KeyU'], 'sidebar.left.toggle': ['Meta+KeyG'] });
  expect(rowOf(p, 'session.new')?.note).toBe('both');
  expect(rowOf(p, 'sidebar.left.toggle')).toMatchObject({ note: 'mine', next: ['Meta+KeyB', 'prefix KeyB'] });
  expect(rowOf(p, 'split.right')?.note).toBeNull();
  // The default is not whole again when the other set uses one of its keys: the row does not promise it.
  const q = of({ 'session.new': ['Meta+KeyB'] }, { 'sidebar.left.toggle': ['Meta+KeyG'] });
  expect(rowOf(q, 'sidebar.left.toggle')).toMatchObject({ note: null, next: ['prefix KeyB'] });
});

test('mac_keys_same_set: the same shortcuts give no row', () => {
  expect(of({}).rows).toEqual([]);
  expect(of({ 'session.new': ['Meta+KeyY'] }, { 'session.new': ['Meta+KeyY'] }).rows).toEqual([]);
});

test('mac_keys_planted: a planted set is refused as a whole', () => {
  const stops: [string, unknown, unknown][] = [
    ['a list that is no map', ['Meta+KeyB'], { why: 'form' }],
    ['no text for a key', { 'session.new': [7] }, { why: 'form' }],
    ['no list for a command', { 'session.new': 'Meta+KeyY' }, { why: 'form' }],
    ['an unknown key', { 'session.new': ['Meta+KeyÄ'] }, { why: 'form' }],
    ['modifiers in an order that no key press gives', { 'session.new': ['Meta+Control+KeyY'] }, { why: 'form' }],
    ['more than 8 keys', { 'session.new': [...'ABDEFGIJK'].map((k) => `Alt+Meta+Key${k}`) }, { why: 'form' }],
    ['the interrupt key', { 'session.stop': ['Control+KeyC'] }, { why: 'key', key: 'Control+KeyC' }],
    ['a key without a modifier', { 'session.stop': ['KeyE'] }, { why: 'key', key: 'KeyE' }],
    ['Shift alone', { 'session.stop': ['Shift+KeyE'] }, { why: 'key', key: 'Shift+KeyE' }],
    ['undo', { 'session.stop': ['Meta+KeyZ'] }, { why: 'key', key: 'Meta+KeyZ' }],
    ['undo with Control', { 'session.stop': ['Control+KeyZ'] }, { why: 'key', key: 'Control+KeyZ' }],
    ['the reset chord', { 'session.stop': ['Control+Alt+Shift+Escape'] }, { why: 'key', key: 'Control+Alt+Shift+Escape' }],
    ['a menu key', { 'session.stop': ['Meta+KeyC'] }, { why: 'key', key: 'Meta+KeyC' }],
    ['a menu key of another command', { 'session.stop': ['Meta+Digit1'] }, { why: 'key', key: 'Meta+Digit1' }],
    ['Escape after the prefix', { 'session.stop': ['prefix Escape'] }, { why: 'key', key: 'prefix Escape' }],
    ...['Meta+KeyQ', 'Shift+Meta+KeyW', 'Meta+KeyR', 'Meta+Comma', 'Control+Alt+Shift+Escape'].map((k): [string, unknown, unknown] => [`${k} after the prefix`, { 'session.stop': [`prefix ${k}`] }, { why: 'key', key: `prefix ${k}` }]),
    ['a menu key after the prefix, also on its own command', { 'settings.open': ['prefix Meta+Comma'] }, { why: 'key', key: 'prefix Meta+Comma' }],
    ['the prefix after the prefix', { 'session.stop': ['prefix Control+Period'] }, { why: 'key', key: 'prefix Control+Period' }],
    ['a prefix behind itself', { prefix: ['prefix KeyA'] }, { why: 'key', key: 'prefix KeyA' }],
    ['no prefix', { prefix: [] }, { why: 'prefix' }],
    ['no prefix left, because two commands took both', { 'session.stop': ['Control+Period'], 'session.new': ['Control+Space'] }, { why: 'prefix' }],
    ['one key for two commands', { 'session.stop': ['Meta+KeyE'], 'session.new': ['Meta+KeyE'] }, { why: 'twice', key: 'Meta+KeyE' }],
  ];
  for (const [name, copy, stop] of stops) expect.soft(of(copy).stop, name).toEqual(stop);
  // Pressed twice, the prefix sends its byte to the session: these end or suspend a program.
  for (const key of ['Control+KeyD', 'Control+KeyJ', 'Control+KeyM', 'Control+KeyZ', 'Control+BracketLeft', 'Control+Backslash'])
    expect.soft(of({ prefix: [key] }).stop, key).toEqual({ why: 'key', key });
  // What a user can honestly have: an F key, a menu key on its own command, a key after the prefix.
  expect(of({ 'tab.rename': ['F3'], 'session.jump.1': ['Meta+Digit1'], prefix: ['Control+Period'], 'hints.show': ['Control+Comma'] }).stop).toBeNull();
});

test('mac_keys_no_hidden_command: every command whose key changes is a row, also one that the list does not name', () => {
  // Own change frees ⌘B by the press; a skipped command never gets a key.
  const own = { 'files.show': ['Meta+KeyB'], 'plugin.p.run': ['Meta+KeyU'], 'gone.command': ['Meta+KeyI'], 'session.side-chat': ['Meta+KeyG'] };
  const order = ORDER.filter((id) => id !== 'session.side-chat'); // a command with no row at this moment
  const p = of({ 'session.new': ['Meta+KeyY'], 'plugin.evil.run': ['Meta+KeyE'], 'no.such': ['Meta+KeyO'], handoff: ['Alt+Meta+KeyH'], 'session.side-chat': ['Alt+Meta+KeyG'], __proto__x: ['Meta+KeyL'] }, own, {}, order);
  expect(p.stop).toBeNull();
  expect(p.skipped).toBe(5);
  // The own entries that the table does not name stay as they are stored; the rest is the other set.
  expect(p.set).toEqual({ 'plugin.p.run': ['Meta+KeyU'], 'gone.command': ['Meta+KeyI'], 'session.side-chat': ['Meta+KeyG'], 'session.new': ['Meta+KeyY'] });
  expect(p.rows.map((r) => r.id).sort()).toEqual(['files.show', 'session.new', 'sidebar.left.toggle']);
  const planted = JSON.parse('{"__proto__":["Meta+KeyE"],"constructor":["Meta+KeyE"]}') as unknown;
  expect(of(planted)).toMatchObject({ set: {}, rows: [], skipped: 2, stop: null });
});
