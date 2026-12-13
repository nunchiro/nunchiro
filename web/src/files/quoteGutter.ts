// The file viewer's quote controls in CodeMirror: a + between the line number and the code (shown for the line under the
// pointer or in focus; one tab stop, Up and Down move it), and one "+ Quote L42–L61" button after a picked range.
import { Compartment, RangeSet, StateEffect, StateField, type EditorState, type Extension } from '@codemirror/state';
import { Decoration, EditorView, gutter, gutterLineClass, GutterMarker, ViewPlugin, WidgetType, type ViewUpdate } from '@codemirror/view';
import { useEffect, type RefObject } from 'react';
import { focusRangeButton, lineSelect, type LineRange } from '../chat/lineSelect';
import '../chat/quote.css';
import { makeT, type Lang } from '../i18n';

type Quote = (from: number, to: number) => void;
const setRange = StateEffect.define<LineRange | null>();
const setHot = StateEffect.define<number | null>();

class Plus extends GutterMarker {
  constructor(
    readonly n: number,
    readonly label: string,
    readonly run: () => void,
  ) {
    super();
  }
  eq(o: Plus) {
    return o.n === this.n && o.label === this.label;
  }
  toDOM() {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'qadd';
    b.tabIndex = -1;
    b.dataset.quoteLine = String(this.n);
    b.setAttribute('aria-label', this.label);
    b.setAttribute('data-tip', this.label);
    b.textContent = '+';
    b.addEventListener('click', this.run);
    return b;
  }
}

class RangeButton extends WidgetType {
  constructor(
    readonly range: LineRange,
    readonly label: string,
    readonly run: () => void,
  ) {
    super();
  }
  eq(o: RangeButton) {
    return o.range[0] === this.range[0] && o.range[1] === this.range[1];
  }
  toDOM() {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'qrange';
    b.textContent = this.label;
    b.addEventListener('click', this.run);
    requestAnimationFrame(() => focusRangeButton(b)); // once it is in the document
    return b;
  }
}

const mark = (elementClass: string) => new (class extends GutterMarker {
  elementClass = elementClass;
})();
const HOT = mark('cm-qhot');

function quoting(quote: Quote): Extension {
  const t = makeT((document.documentElement.lang || 'en') as Lang, navigator.language);
  // Set by the plugin below: clears the picked range before it is quoted.
  let drop = () => {};
  const take = (from: number, to: number) => {
    window.getSelection()?.removeAllRanges();
    drop();
    quote(from, to);
  };
  const state = StateField.define<{ range: LineRange | null; hot: number | null }>({
    create: () => ({ range: null, hot: null }),
    update(v, tr) {
      let { range, hot } = tr.docChanged ? { range: null, hot: null } : v;
      for (const e of tr.effects) {
        if (e.is(setRange)) range = e.value;
        if (e.is(setHot)) hot = e.value;
      }
      return range === v.range && hot === v.hot ? v : { range, hot };
    },
  });
  const lines = (s: EditorState) => {
    const { range } = s.field(state);
    if (!range) return Decoration.none;
    const out = [];
    for (let n = range[0]; n <= range[1]; n++) out.push(Decoration.line({ class: 'cm-qsel' }).range(s.doc.line(n).from));
    if (range[0] < range[1]) {
      const button = new RangeButton(range, t('quote.range', { from: range[0], to: range[1] }), () => take(...range));
      out.push(Decoration.widget({ widget: button, side: 1 }).range(s.doc.line(range[1]).to));
    }
    return Decoration.set(out, true);
  };
  const hot = (s: EditorState) => {
    const { hot } = s.field(state);
    return hot === null ? RangeSet.empty : RangeSet.of([HOT.range(s.doc.line(hot).from)]);
  };

  const controls = ViewPlugin.fromClass(
    class {
      private tab = 0; // the line whose + takes Tab
      private sel: ReturnType<typeof lineSelect>;
      constructor(readonly view: EditorView) {
        this.sel = lineSelect(view.dom, (e) => this.lineAt(e), (range) => view.dispatch({ effects: setRange.of(range) }));
        drop = this.sel.clear;
        view.dom.addEventListener('mousemove', this.move);
        view.dom.addEventListener('mouseleave', this.leave);
        view.dom.addEventListener('keydown', this.key);
        view.dom.addEventListener('focusin', this.focus);
        this.rove();
      }
      update(u: ViewUpdate) {
        if (u.docChanged) queueMicrotask(this.sel.clear);
        if (u.docChanged || u.viewportChanged || u.geometryChanged) this.rove();
      }
      destroy() {
        this.sel.dispose();
        this.view.dom.removeEventListener('mousemove', this.move);
        this.view.dom.removeEventListener('mouseleave', this.leave);
        this.view.dom.removeEventListener('keydown', this.key);
        this.view.dom.removeEventListener('focusin', this.focus);
      }
      lineAt(e: MouseEvent) {
        const el = e.target as Element;
        const inGutter = !!el.closest('.cm-gutters');
        if (!inGutter && !el.closest('.cm-content')) return null;
        const y = e.clientY - this.view.documentTop;
        const block = this.view.lineBlockAtHeight(y);
        return y > block.bottom ? null : { n: this.view.state.doc.lineAt(block.from).number, gutter: inGutter };
      }
      hover(n: number | null) {
        if (n !== this.view.state.field(state).hot) this.view.dispatch({ effects: setHot.of(n) });
      }
      move = (e: MouseEvent) => this.hover(this.lineAt(e)?.n ?? null);
      leave = () => this.hover(null);
      buttons() {
        return [...this.view.dom.querySelectorAll<HTMLButtonElement>('.cm-qgutter button')];
      }
      /** One button in the tab order: the last one focused, else the first line on screen. */
      rove() {
        this.view.requestMeasure({
          key: this,
          read: () => this.buttons(),
          write: (all) => {
            // CodeMirror hides its gutters from assistive technology; these hold buttons, so only the numbers stay hidden.
            this.view.dom.querySelector('.cm-gutters')?.removeAttribute('aria-hidden');
            this.view.dom.querySelector('.cm-lineNumbers')?.setAttribute('aria-hidden', 'true');
            const first = this.view.state.doc.lineAt(this.view.viewport.from).number;
            const keep = all.find((b) => Number(b.dataset.quoteLine) === this.tab) ?? all.find((b) => Number(b.dataset.quoteLine) >= first);
            for (const b of all) b.tabIndex = b === keep ? 0 : -1;
          },
        });
      }
      focus = (e: FocusEvent) => {
        const b = (e.target as Element).closest<HTMLButtonElement>('.cm-qgutter button');
        if (!b) return;
        this.tab = Number(b.dataset.quoteLine);
        for (const other of this.buttons()) other.tabIndex = other === b ? 0 : -1;
      };
      key = (e: KeyboardEvent) => {
        const step = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : 0;
        const b = (e.target as Element).closest<HTMLButtonElement>('.cm-qgutter button');
        if (!step || !b) return;
        e.preventDefault();
        const all = this.buttons();
        all[all.indexOf(b) + step]?.focus();
      };
    },
  );
  const plus = gutter({
    class: 'cm-qgutter',
    lineMarker(view, block) {
      const n = view.state.doc.lineAt(block.from).number;
      return new Plus(n, t('quote.line', { n }), () => take(n, n));
    },
  });
  return [state, EditorView.decorations.compute([state], lines), gutterLineClass.compute([state], hot), plus, controls];
}

const slot = new Compartment();

/** Adds the controls to the viewer's `view` while `quote` is given; `made` is what recreates the view. */
export function useQuoteGutter(view: RefObject<EditorView | null>, quote: Quote | undefined, made: unknown[]) {
  useEffect(() => {
    const v = view.current;
    if (!v) return;
    const apply = () => {
      const ext = quote ? quoting(quote) : [];
      v.dispatch({ effects: slot.get(v.state) === undefined ? StateEffect.appendConfig.of(slot.of(ext)) : slot.reconfigure(ext) });
    };
    apply();
    // A language change renames the buttons.
    const ob = new MutationObserver(apply);
    ob.observe(document.documentElement, { attributes: true, attributeFilter: ['lang'] });
    return () => ob.disconnect();
  }, [view, quote, ...made]); // eslint-disable-line react-hooks/exhaustive-deps -- `made` is the caller's list
}
