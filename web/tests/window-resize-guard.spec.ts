// Every window of the app can be resized by hand through the one shared frame (chrome/ResizeHandles.tsx), or stands below
// with its reason. No page and no core, only the source: a new window (a dialog role, a <dialog>, a popover, showModal)
// fails here until it is in a ResizeFrame, beside ResizeHandles, or listed.
// Not found: a window with none of these marks, as the sub-agent output, which is named by hand.
import { expect, test } from '@playwright/test';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseAst } from 'vite';

const SRC = fileURLToPath(new URL('../src', import.meta.url));

/** `file class` of each window that cannot be resized by hand, and why. */
const FIXED: Record<string, string> = {
  'NewSession.tsx newtab': 'not decided yet: it holds a form, and opens at its button',
  'NewSession.tsx wnotice': 'a short question',
  'Palette.tsx palette glass': 'a short pick, at a fixed place',
  'approval/PermissionSheet.tsx ps': 'the setup script question: own part, waits for its new look',
  'approval/PermissionSheet.tsx ps 2': 'the permission question: own part, waits for its new look',
  'board/EditPanel.tsx bep': 'a panel in the Board, with the size of the Board',
  'chrome/MemoryWait.tsx memwait-pop glass': 'a bubble at its button',
  'chrome/UsageBlock.tsx usg-pop glass': 'a bubble at its button',
  'diff/GitPush.tsx dpush': 'a short question in its row',
  'features/extensions.tsx AlertSheet': '"Turn on ...?": own part, waits for its new look',
  'files/QuickOpen.tsx palette glass': 'a short pick, at a fixed place',
  'images/Thumbnail.tsx iview': 'the image takes the app window',
  'layout/ProjectPicker.tsx pick': 'a menu at its button',
  'lead/LeaderDialog.tsx palette wtdlg rmdlg ldlg': 'a wait state with one line; its form is resized',
  'pairing/PairSheet.tsx pair-sheet': 'a short question',
  'picker/ModelPopover.tsx pk-menu pk-pop': 'a menu at its button',
  'pr/PrView.tsx pr-confirm': 'a short question in a window that is resized',
  'queue/Knock.tsx kpop glass': 'a bubble at its row',
  'settings/lifetime/QuitDialog.tsx modal': 'the notice at closing the window: a short text',
  'tree/DecisionLine.tsx peek glass light-you light-edge': 'a bubble at its row',
  'tree/Dialogs.tsx palette gname': 'one name field',
  'tree/Dialogs.tsx palette tpick': 'a short pick, at a fixed place',
  'tree/HeadBars.tsx hpop glass': 'a bubble at its row',
  'tree/LocationPopover.tsx hpop locpop glass': 'a bubble at its row',
};

type Node = { type: string; start: number; end: number; [key: string]: any };

/** The windows of one file that nothing resizes, each as `file class`. */
function fixedIn(name: string, text: string): string[] {
  const all: { n: Node; up: Node[] }[] = [];
  const walk = (n: Node, up: Node[]) => {
    all.push({ n, up });
    for (const v of Object.values(n).flat()) if (v && typeof v === 'object' && typeof v.type === 'string') walk(v, [n, ...up]);
  };
  walk(parseAst(text, { lang: name.endsWith('.ts') ? 'ts' : 'tsx' }) as unknown as Node, []);
  const src = (n?: Node | null) => (n ? text.slice(n.start, n.end) : '');
  const tag = (n: Node) => src(n.openingElement.name);
  const attr = (n: Node, k: string): Node | undefined => n.openingElement.attributes.find((a: Node) => a.type === 'JSXAttribute' && src(a.name) === k);
  const elements = all.filter(({ n }) => n.type === 'JSXElement');
  const frames = elements.filter(({ n }) => tag(n) === 'ResizeFrame').map(({ n }) => n);
  const within = (n: Node, outer?: Node) => !!outer && outer.start <= n.start && n.end <= outer.end;
  const component = (up: Node[]) => up.filter((u) => /Function/.test(u.type)).at(-1);
  /** What a frame resizes: only its first child. A frame with `dialog` is a window itself, so a window in it is another one. */
  const framed = (f: Node) => (attr(f, 'dialog') ? undefined : (f.children as Node[]).find((c) => src(c).trim()));
  const handles = elements.filter(({ n }) => tag(n) === 'ResizeHandles');
  /** Directly in a frame (or kept in a variable that is), or the box of handles. A window in a window counts by itself. */
  const resized = ({ n, up }: { n: Node; up: Node[] }) => {
    const parent = up.find((u) => u.type === 'JSXElement');
    if (parent && frames.includes(parent) && within(n, framed(parent))) return true;
    const kept = up.slice(0, up.findIndex((u) => u.type === 'JSXElement' || /Function/.test(u.type)) + 1).find((u) => u.type === 'VariableDeclarator');
    if (kept && elements.some((f) => tag(f.n) === 'ResizeFrame' && component(f.up) === component(up) && src(framed(f.n)) === `{${src(kept.id)}}`)) return true;
    const ref = src(attr(n, 'ref')?.value);
    return !!ref && handles.some((h) => src(attr(h.n, 'box')?.value) === ref && component(h.up) === component(up));
  };
  // The shared question sheet (tree/Dialogs.tsx) without a size name.
  const refused = elements.filter(({ n }) => tag(n) === 'AlertSheet' && src(attr(n, 'resize')?.value) === '{null}').map(() => `${name} AlertSheet`);
  const windows = elements.filter(({ n }) => /^[a-z]/.test(tag(n)) && (tag(n) === 'dialog' || attr(n, 'popover') || /['"](alert)?dialog['"]/.test(src(attr(n, 'role')))));
  const fixed = windows.filter((w) => !resized(w)).map(({ n }) => `${name} ${/\w[\w -]*\w/.exec(src(attr(n, 'className')?.value))?.[0] ?? tag(n)}`);
  // showModal on an element that is no <dialog> and no frame of the same component.
  const calls = all.filter(({ n }) => n.type === 'CallExpression' && n.callee.type === 'MemberExpression');
  const opens = ({ n, up }: { n: Node; up: Node[] }) => {
    const ref = /^\w+/.exec(src(n.callee.object))?.[0];
    const own = elements.filter((e) => (tag(e.n) === 'dialog' || attr(e.n, 'dialog')) && component(e.up) === component(up)).map((e) => src(e.n.openingElement));
    const spread = all.filter((v) => v.n.type === 'VariableDeclarator' && component(v.up) === component(up) && own.some((o) => o.includes(`...${src(v.n.id)}`))).map((v) => src(v.n.init));
    return [...own, ...spread].some((o) => new RegExp(`\\bref(=\\{|: )${ref}\\b`).test(o) || (ref === 'ref' && /[{,] ref[ ,]/.test(o)));
  };
  const loose = calls.filter((c) => c.n.callee.property.name === 'showModal' && !opens(c)).map(() => `${name} showModal`);
  // A window made without JSX.
  const made = calls.filter(({ n }) => /^(createElement\('dialog'|setAttribute\(('popover'|'role', '(alert)?dialog'))/.test(src(n).slice(n.callee.property.start - n.start).replaceAll('"', "'"))).map(() => `${name} made`);
  // A second window of the same class in one file gets a number, so that it needs a reason of its own.
  return [...fixed, ...refused, ...loose, ...made].map((w, i, l) => (l.indexOf(w) < i ? `${w} ${l.slice(0, i + 1).filter((x) => x === w).length}` : w));
}

test('window_resize_guard: every window resizes by hand or is listed with its reason', () => {
  const files = readdirSync(SRC, { recursive: true, encoding: 'utf8' }).filter((f) => /\.tsx?$/.test(f));
  const found = files.flatMap((f) => fixedIn(relative(SRC, join(SRC, f)), readFileSync(join(SRC, f), 'utf8')));
  // Also an entry that matches nothing any more fails: take it out.
  expect(found.sort()).toEqual(Object.keys(FIXED).sort());
  for (const [window, reason] of Object.entries(FIXED)) expect(reason.length, window).toBeGreaterThan(10);
  // It has no dialog role, so the search above does not see it.
  expect(readFileSync(join(SRC, 'tree/KidPeek.tsx'), 'utf8')).toContain('<ResizeHandles ');
});

test('window_resize_guard_finds: a new window in each form is found, a resized one is not', () => {
  const one = (jsx: string) => fixedIn('New.tsx', `function New() { return ${jsx}; }`);
  for (const jsx of ['<div className="new" role="dialog" />', '<div className="new" role={asks ? "alertdialog" : undefined}><p /></div>', '<dialog ref={ref} className="new" />', '<div className="new" popover="auto" />', '<div><ResizeFrame name="a" min={m}><p /></ResizeFrame><div className="new" role="dialog" /></div>']) expect(one(jsx), jsx).toEqual(['New.tsx new']);
  expect(one('<div><AlertSheet resize={null} /><p role="dialog" className="new" /><p role="dialog" className="new" /></div>')).toEqual(['New.tsx new', 'New.tsx new 2', 'New.tsx AlertSheet']);
  expect(fixedIn('New.tsx', 'function New() { ref.current.showModal(); return make(ref); }')).toEqual(['New.tsx showModal']);
  for (const jsx of ['<ResizeFrame name="a" min={m}><div role="dialog" /></ResizeFrame>', '<div ref={b} role="dialog"><ResizeHandles box={b} /></div>', '<div><div ref={b} role="dialog" /><ResizeHandles box={b} /></div>', '<ResizeFrame name="a" min={m}>{a ? <div role="dialog" /> : <div role="alertdialog" />}</ResizeFrame>']) expect(one(jsx), jsx).toEqual([]);
  // A second window beside or in a resized one counts by itself.
  const inner = '<div className="new" popover="auto" />';
  for (const jsx of [`<ResizeFrame name="a" min={m}><div role="dialog">${inner}</div></ResizeFrame>`, `<ResizeFrame name="a" min={m}><div role="dialog" />${inner}</ResizeFrame>`, `<ResizeFrame name="a" min={m} dialog={{ ref }}>${inner}</ResizeFrame>`, `<div ref={b} role="dialog">${inner}<ResizeHandles box={b} /></div>`, `<div><div ref={b} role="dialog" />${inner}<ResizeHandles box={b} /></div>`]) expect(one(jsx), jsx).toEqual(['New.tsx new']);
  // The same name in another component.
  expect(fixedIn('New.tsx', 'function Old() { const card = <div role="dialog" />; return <ResizeFrame name="a" min={m}>{card}</ResizeFrame>; } function New() { const card = <div className="new" role="dialog" />; return card; }')).toEqual(['New.tsx new']);
  const frame = 'return <ResizeFrame name="a" min={m} dialog={{ ref: first }}><p /></ResizeFrame>;';
  expect(fixedIn('New.tsx', `function New() { first.current?.showModal(); ${frame} }`)).toEqual([]);
  expect(fixedIn('New.tsx', `function New() { first.current?.showModal(); second.current?.showModal(); ${frame} }`)).toEqual(['New.tsx showModal']);
  expect(fixedIn('New.tsx', `function Old() { first.current?.showModal(); ${frame} } function New() { first.current?.showModal(); return make(first); }`)).toEqual(['New.tsx showModal']);
  expect(fixedIn('new.ts', 'const same = <T>(x: T) => x; export function ask() { const d = document.createElement("dialog"); d.showModal(); }')).toEqual(['new.ts showModal', 'new.ts made']);
  expect(fixedIn('new.ts', "export const ask = (d: HTMLElement) => d.setAttribute('popover', 'auto');")).toEqual(['new.ts made']);
  expect(fixedIn('New.tsx', 'function New() { const panel = <div role="dialog" />; return <ResizeFrame name="a" min={m}>{panel}</ResizeFrame>; }')).toEqual([]);
});
