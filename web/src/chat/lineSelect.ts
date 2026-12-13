// Picking a range of code lines, shared by the Diff's table and the file viewer's CodeMirror: drag across lines, or
// click a line number and Shift+click (or Shift+Enter on a line's +) another. Esc drops it. One range in the window.
export type LineRange = [number, number];
/** The code line under a mouse event: its number, and whether the pointer is on its line number. */
export type LineAt = (e: MouseEvent) => { n: number; gutter: boolean } | null;

let dropOther: (() => void) | null = null;
const span = (a: number, b: number): LineRange => (a < b ? [a, b] : [b, a]);

/** Puts focus on a new range button, so Enter quotes and Esc drops the range. Not while text is selected (a drag): focus
 *  there drops the selection in WebKit, and with it Cmd+C. */
export function focusRangeButton(b: HTMLButtonElement | null) {
  if (b && window.getSelection()?.isCollapsed !== false) b.focus({ preventScroll: true });
}

/** Listens on `root`; `show` gets the picked range. A line's + button carries `data-quote-line`. A drag keeps the
 *  browser's own text selection, so copying code still works. */
export function lineSelect(root: HTMLElement, lineAt: LineAt, show: (r: LineRange | null) => void) {
  let anchor: number | null = null;
  let range: LineRange | null = null;
  let pressed: ReturnType<LineAt> = null;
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
    if (range) set(null);
  };
  const extend = (n: number) => {
    anchor ??= n;
    set(span(anchor, n));
  };
  const down = (e: MouseEvent) => {
    pressed = null;
    if (e.button !== 0) return;
    if (e.shiftKey) e.preventDefault(); // Shift+click picks lines, not text
    if (!(e.target as Element).closest('button, input, textarea, a')) pressed = lineAt(e);
  };
  const up = (e: MouseEvent) => {
    const from = pressed;
    pressed = null;
    if (!from || !root.contains(e.target as Node)) return;
    const at = lineAt(e);
    if (!at) return;
    if (e.shiftKey) extend(at.n);
    else if (at.n !== from.n || from.gutter) {
      anchor = from.n;
      set(span(from.n, at.n));
    } else clear();
  };
  // Capture: with Shift the + picks a range and its own click does not run.
  const click = (e: MouseEvent) => {
    const plus = (e.target as Element).closest<HTMLElement>('[data-quote-line]');
    if (!plus || !e.shiftKey) return;
    e.preventDefault();
    e.stopPropagation();
    extend(Number(plus.dataset.quoteLine));
  };
  const esc = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || !range || e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    e.stopPropagation();
    clear();
  };
  root.addEventListener('mousedown', down, true);
  root.addEventListener('click', click, true);
  root.addEventListener('keydown', esc);
  document.addEventListener('keydown', esc);
  document.addEventListener('mouseup', up);
  return {
    clear,
    dispose() {
      root.removeEventListener('mousedown', down, true);
      root.removeEventListener('click', click, true);
      root.removeEventListener('keydown', esc);
      document.removeEventListener('keydown', esc);
      document.removeEventListener('mouseup', up);
      if (dropOther === clear) dropOther = null;
    },
  };
}
