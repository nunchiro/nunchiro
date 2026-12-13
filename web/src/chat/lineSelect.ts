// Picking a range of code lines, shared by the Diff's table and the file viewer's CodeMirror: drag across lines, or
// click a line number and Shift+click (or Shift+Enter on a line's +) another. Esc drops it. One range in the window.
// Also the +'s keyboard: one of them takes Tab, Up and Down move it.
export type LineRange = [number, number];
/** The code line under a mouse event: its number, and whether the pointer is on its line number. */
export type LineAt = (e: MouseEvent) => { n: number; gutter: boolean } | null;
/** For a release off any code line: the farthest line from `from` that a pointer at height `y` has passed, else `from`. */
export type LineNear = (y: number, from: number) => number;

const PLUS = '[data-quote-line]';
const OVERLAY = 'dialog, [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]';

let dropOther: (() => void) | null = null;
const span = (a: number, b: number): LineRange => (a < b ? [a, b] : [b, a]);
const lineOf = (b: HTMLElement) => Number(b.dataset.quoteLine);

/** Puts focus on a new range button, so Enter quotes and Esc drops the range. Not while text is selected (a drag): focus
 *  there drops the selection in WebKit, and with it Cmd+C. */
export function focusRangeButton(b: HTMLButtonElement | null) {
  if (b && window.getSelection()?.isCollapsed !== false) b.focus({ preventScroll: true });
}

/** Listens for presses on `root`'s lines; `show` gets the picked range. A line's + button carries `data-quote-line`. A
 *  drag keeps the browser's own text selection, so copying code still works. */
export function lineSelect(root: HTMLElement, lineAt: LineAt, lineNear: LineNear, show: (r: LineRange | null) => void) {
  let anchor: number | null = null;
  let range: LineRange | null = null;
  let pressed: ReturnType<LineAt> = null;
  let tab = 0; // the line whose + takes Tab
  const set = (r: LineRange | null) => {
    range = r;
    if (r && dropOther !== clear) {
      dropOther?.();
      dropOther = clear;
    }
    show(r);
  };
  const clear = () => {
    anchor = null;
    pressed = null; // its line may be gone
    if (range) set(null);
  };
  const extend = (n: number) => {
    anchor ??= n;
    set(span(anchor, n));
  };
  // On the window, so that a press elsewhere also forgets one whose release never came (a text drag-and-drop has none).
  const down = (e: MouseEvent) => {
    pressed = null;
    const el = e.target as Element;
    if (e.button !== 0 || !root.contains(el) || el.closest('button, input, textarea, a')) return;
    pressed = lineAt(e);
    if (pressed && e.shiftKey) e.preventDefault(); // Shift+click picks lines, not text
  };
  // On the window too: a drag often ends on a removed line, a hunk header, below the last row or outside `root`.
  const up = (e: MouseEvent) => {
    const from = pressed;
    if (!from || e.button !== 0) return;
    pressed = null;
    const under = root.contains(e.target as Node) ? lineAt(e) : null;
    const box = root.getBoundingClientRect();
    const to = under?.n ?? lineNear(Math.min(Math.max(e.clientY, box.top), box.bottom - 1), from.n);
    if (e.shiftKey) extend(to);
    else if (to !== from.n || from.gutter) {
      anchor = from.n;
      set(span(from.n, to));
    } else clear();
  };
  // Capture: with Shift the + picks a range and its own click does not run.
  const click = (e: MouseEvent) => {
    const plus = (e.target as Element).closest<HTMLElement>(PLUS);
    if (!plus || !e.shiftKey) return;
    e.preventDefault();
    e.stopPropagation();
    extend(lineOf(plus));
  };
  const esc = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || !range || e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
    // A hidden tab's range, or a modal or menu that does not hold these lines, leaves Esc to what is in front.
    const over = (e.target as Element | null)?.closest?.(OVERLAY);
    if (root.closest('[hidden], [inert]') || root.offsetParent === null || (over && !over.contains(root))) return;
    e.preventDefault();
    e.stopPropagation();
    // A focused range button goes away: its focus goes to the last line's +, not to the page.
    const held = document.activeElement;
    if (held?.matches('.qrange') && root.contains(held)) root.querySelector<HTMLElement>(`[data-quote-line="${range[1]}"]`)?.focus({ preventScroll: true });
    clear();
  };
  const plusses = () => [...root.querySelectorAll<HTMLButtonElement>(PLUS)];
  /** One + in the tab order: the last one focused, else the first from line `first` on. */
  const rove = (first = 0) => {
    const all = plusses();
    const keep = all.find((b) => lineOf(b) === tab) ?? all.find((b) => lineOf(b) >= first);
    for (const b of all) b.tabIndex = b === keep ? 0 : -1;
  };
  const focus = (e: FocusEvent) => {
    const b = (e.target as Element).closest<HTMLButtonElement>(PLUS);
    if (!b) return;
    tab = lineOf(b);
    rove();
  };
  const arrows = (e: KeyboardEvent) => {
    const step = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : 0;
    const b = (e.target as Element).closest<HTMLButtonElement>(PLUS);
    if (!step || !b) return;
    e.preventDefault();
    const all = plusses();
    all[all.indexOf(b) + step]?.focus();
  };
  window.addEventListener('mousedown', down, true);
  window.addEventListener('mouseup', up, true);
  root.addEventListener('click', click, true);
  root.addEventListener('focusin', focus);
  root.addEventListener('keydown', arrows);
  root.addEventListener('keydown', esc);
  document.addEventListener('keydown', esc);
  return {
    clear,
    rove,
    dispose() {
      window.removeEventListener('mousedown', down, true);
      window.removeEventListener('mouseup', up, true);
      root.removeEventListener('click', click, true);
      root.removeEventListener('focusin', focus);
      root.removeEventListener('keydown', arrows);
      root.removeEventListener('keydown', esc);
      document.removeEventListener('keydown', esc);
      if (dropOther === clear) dropOther = null;
    },
  };
}
