// Semantic controls (WebKit answers an Accessibility press, AXPress, only on a native button or link, or on an element with
// a role and a handler it can act on): no page, no core, only the source. Every click handler on a `<div>`, `<span>`, `<li>`
// and the like in web/src is read here and has to be one of the kinds below; a new one fails this spec until it is a
// `<button type="button">` or is listed with its reason. A native button gives the press, Space and Enter for free.
import { expect, test } from '@playwright/test';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const SRC = fileURLToPath(new URL('../src', import.meta.url));
const NATIVE = new Set(['button', 'a', 'input', 'select', 'textarea', 'option', 'summary']);
/** A widget item: the container holds the focus and the keys (listbox, menu, tree), the item takes the click. */
const ITEM_ROLES = new Set(['option', 'menuitem', 'menuitemradio', 'treeitem']);

type Tag = { file: string; line: number; tag: string; text: string; flat: string };

/** The end of a `{ ... }` expression that starts at `i`: strings, template literals, comments and nested braces skipped. */
function skipBraces(s: string, i: number): number {
  let depth = 0;
  for (; i < s.length; i++) {
    const c = s[i];
    if (c === '{') depth++;
    else if (c === '}' && --depth === 0) return i + 1;
    else if (c === '"' || c === "'") i = skipString(s, i);
    else if (c === '`') i = skipTemplate(s, i);
    else if (c === '/' && s[i + 1] === '/') i = s.indexOf('\n', i) - 1;
    else if (c === '/' && s[i + 1] === '*') i = s.indexOf('*/', i) + 1;
  }
  return i;
}
function skipString(s: string, i: number): number {
  for (let j = i + 1; j < s.length; j++) {
    if (s[j] === '\\') j++;
    else if (s[j] === s[i]) return j;
  }
  return s.length;
}
function skipTemplate(s: string, i: number): number {
  for (let j = i + 1; j < s.length; j++) {
    if (s[j] === '\\') j++;
    else if (s[j] === '`') return j;
    else if (s[j] === '$' && s[j + 1] === '{') j = skipBraces(s, j + 1) - 1;
  }
  return s.length;
}

/** Every opening tag of a lower-case element in a file; `flat` is its text with every `{...}` emptied and comments removed. */
function tagsOf(file: string, s: string): Tag[] {
  const out: Tag[] = [];
  for (const m of s.matchAll(/<([a-z][a-z0-9]*)(?=[\s/>])/g)) {
    let i = m.index! + m[0].length;
    let flat = m[0];
    for (; i < s.length; i++) {
      const c = s[i];
      if (c === '{') {
        const end = skipBraces(s, i);
        flat += '{}';
        i = end - 1;
      } else if (c === '"' || c === "'") {
        const end = skipString(s, i);
        flat += s.slice(i, end + 1);
        i = end;
      } else if (c === '/' && s[i + 1] === '/') i = s.indexOf('\n', i);
      else if (c === '/' && s[i + 1] === '*') i = s.indexOf('*/', i) + 1;
      else if (c === '>') break;
      else flat += c;
    }
    out.push({ file, line: s.slice(0, m.index).split('\n').length, tag: m[1], text: s.slice(m.index, i + 1), flat });
  }
  return out;
}

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? sources(join(dir, e.name)) : e.name.endsWith('.tsx') ? [join(dir, e.name)] : []));
}
const all = sources(SRC).flatMap((f) => tagsOf(relative(SRC, f), readFileSync(f, 'utf8')));
const has = (t: Tag, attr: string) => new RegExp(`\\s${attr}(=|\\s|/|$)`).test(t.flat);
const role = (t: Tag) => /\srole="([\w-]+)"/.exec(t.flat)?.[1];

/** A click handler that is not a control of its own, each with the control or reason that stands in for it. */
const NOT_CONTROLS: { file: string; needle: string; why: string }[] = [
  { file: 'Sidebar.tsx', needle: 'data-wt={l.path}', why: 'capture wrapper of a worktree row: reads the click, never takes it; the row inside is a button' },
  { file: 'board/CardParts.tsx', needle: 'className="bhist"', why: 'stops the card behind from taking a click in its history list' },
  { file: 'board/DoneFacts.tsx', needle: 'className="bdetail"', why: 'stops the card behind from taking a click in its detail popover; its trigger is a native button' },
  { file: 'board/WatchDetail.tsx', needle: 'onClickCapture={settle}', why: 'drops the second click of the double click that opened the panel; its controls are native buttons' },
  { file: 'images/Chips.tsx', needle: 'className="iname"', why: 'the chip name forwards a click to the thumbnail button beside it' },
  { file: 'images/Thumbnail.tsx', needle: 'className="iview"', why: 'a dialog: a click on its backdrop closes it, Esc and the close button do the same' },
  { file: 'queue/Knock.tsx', needle: 'className="knocks"', why: 'stops a click on a knock button from reaching the row behind' },
  { file: 'settings/accounts/head.tsx', needle: 'data-row={id}', why: 'the head row: a larger pointer target over two native buttons (the name and the chevron)' },
  { file: 'settings/accounts/sections.tsx', needle: 'className="acct-menu"', why: 'closes the ⋯ menu after one of its buttons ran' },
  { file: 'settings/accounts/updates.tsx', needle: 'upd-pop', why: 'stops a click in the update popover from reaching the head row; it is a details with a summary' },
  { file: 'settings/machines/Overview.tsx', needle: 'data-machine-item={m.id}', why: 'table row holds a select and a native button for the machine name; row click is a larger pointer target' },
  { file: 'settings/shell/Row.tsx', needle: '<span id={id}', why: 'a row name that works as the label of the row\'s switch (an input with role=switch)' },
  { file: 'tree/Dialogs.tsx', needle: 'onClickCapture={once}', why: 'stops the second click of a double click and does nothing by itself; every action of the question is a native button' },
  { file: 'tree/DecisionLine.tsx', needle: 'data-line={line.key}', why: 'a group with a tab stop and keys; a click on the line opens details, which its info button does' },
];

const hits = all.filter((t) => !NATIVE.has(t.tag) && /\sonClick(Capture)?=/.test(t.flat));
const isBackdrop = (t: Tag) => /className="[^"]*scrim/.test(t.flat) || (t.tag === 'div' && /className="[^"]*scrim/.test(t.text));
const note = (t: Tag) => NOT_CONTROLS.find((n) => n.file === t.file && t.text.includes(n.needle));

test('no_clickable_div: a click handler on a non-native element is an item, a backdrop, a presenter or a listed non-control', () => {
  const bad = hits
    .filter((t) => !ITEM_ROLES.has(role(t) ?? '') && role(t) !== 'presentation' && !isBackdrop(t) && !note(t))
    .filter((t) => !(role(t) === 'button' && has(t, 'tabIndex') && has(t, 'onKeyDown')))
    .map((t) => `${t.file}:${t.line} <${t.tag}>: make it a <button type="button">, or list it in NOT_CONTROLS with its reason`);
  expect(bad).toEqual([]);
});

test('not_controls_current: every listed non-control still exists, so the list never carries a stale reason', () => {
  const stale = NOT_CONTROLS.filter((n) => !hits.some((t) => t.file === n.file && t.text.includes(n.needle))).map((n) => `${n.file}: ${n.needle}`);
  expect(stale).toEqual([]);
});

/** A role=button whose key handler is not on its own tag: the board card's keys arrive from its container or spread props. */
const KEYS_ELSEWHERE = ['board/CardView.tsx'];

test('role_button_operable: a role=button element that is no native button has a tab stop and a key handler', () => {
  const bad = all
    .filter((t) => !NATIVE.has(t.tag) && role(t) === 'button' && !KEYS_ELSEWHERE.includes(t.file) && !(has(t, 'tabIndex') && has(t, 'onKeyDown')))
    .map((t) => `${t.file}:${t.line} <${t.tag} role="button"> has no tabIndex and onKeyDown: use a <button type="button">`);
  expect(bad).toEqual([]);
});

test('native_controls: the Providers head name and the Keyboard key slot are native buttons', () => {
  const head = all.filter((t) => t.file === 'settings/accounts/head.tsx' && t.tag === 'button' && t.text.includes('prv-name'));
  expect(head).toHaveLength(1);
  expect(head[0].flat).toContain('type="button"');
  expect(has(head[0], 'aria-expanded')).toBe(true);
  expect(has(head[0], 'onClick')).toBe(true);
  const slot = all.filter((t) => t.file === 'settings/keys/KeysPage.tsx' && t.text.includes('className="kslot"'));
  expect(slot.map((t) => t.tag)).toEqual(['button']);
  expect(slot[0].flat).toContain('type="button"');
  expect(has(slot[0], 'onClick')).toBe(true);
  expect(role(slot[0])).toBeUndefined();
});
