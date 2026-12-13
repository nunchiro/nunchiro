// The window's layout state: the saved layout (mirrors layout.toml), the edit-mode draft, and up to 3 undo steps.
// Every change goes through `run`, so the edit command line, drags, bindings and the CLI behave the same.
import type { LayoutFile } from '../api';
import { makeT, type Key, type Lang, type T } from '../i18n';
import { format } from './command';
import { apply, defaultLayout, dropCentreBoard, kindOf, leaves, migrateNode, withoutRetired, type Kind, type Layout, type Measure, type Op } from './model';
import { docT, OwnWords, rawError } from '../errors';

/** The window's catalogue for words raised outside a component or without the window's `t` (a thrown refusal, a toast): App sets
 *  <html lang> from the language setting (useAppSettings). English where there is no document (a node test). */
export const words = (): T => makeT((typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en') as Lang, typeof navigator === 'undefined' ? 'en' : navigator.language);
/** A zone shows a session's chat: a terminal, following the open session or pinned to one (pinning the centre is allowed). */
const centre = (l: Layout) => leaves(l.root).some((z) => z.widgets.some((w) => kindOf(w) === 'terminal'));

export const HISTORY = 3;

/** Key-order-independent equality (the core writes fields in its own order). */
export function same(a: unknown, b: unknown): boolean {
  const norm = (v: unknown): unknown =>
    Array.isArray(v) ? v.map(norm) : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).sort(([x], [y]) => (x < y ? -1 : 1)).map(([k, x]) => [k, norm(x)])) : v;
  return JSON.stringify(norm(a)) === JSON.stringify(norm(b));
}

export const count = (l: Layout, kind: Kind) => leaves(l.root).reduce((n, z) => n + z.widgets.filter((w) => kindOf(w) === kind).length, 0);

export class LayoutStore {
  saved: Layout = defaultLayout();
  draft: Layout | null = null;
  history: Layout[] = [];
  /** layout.toml does not parse: the window keeps its last good layout and names the line. */
  fileError: string | null = null;
  saveError: string | null = null;
  /** Another window, the CLI or a hand edit changed the file while this window was editing. */
  outside = false;
  /** Status-bar note: an outside change cleared the undo history. */
  notice = '';
  echo = '';
  private before: Layout[] = [];
  private subs = new Set<() => void>();
  private version = 0;
  /** v25f: the last load took a Board tab out of the centre zone; the window opens the Board modal and clears it. */
  boardMoved = false;

  /** `say`: the words of a refusal; the window's language by default (a node test passes its own tables). */
  constructor(
    private persist: (l: Layout) => Promise<unknown>,
    private say: (key: Key) => string = (key) => words()(key),
  ) {}

  get current() {
    return this.draft ?? this.saved;
  }
  get editing() {
    return this.draft !== null;
  }
  subscribe = (f: () => void) => {
    this.subs.add(f);
    return () => void this.subs.delete(f);
  };
  snapshot = () => this.version;
  private emit() {
    this.version++;
    for (const f of this.subs) f();
  }

  fromFile(f: LayoutFile) {
    if (f.error) this.fileError = f.error;
    else {
      this.fileError = null;
      // A good file wins over a change this window could not save.
      this.saveError = null;
      const next = f.layout ? { ...f.layout, root: migrateNode(withoutRetired(f.layout.root) ?? defaultLayout().root) } : defaultLayout(); // ticket 1070: a file that still names Agents loads without it; legacy waiting migrates to needs_you
      // The core sends no event for this window's own writes, so any other change is from outside.
      if (!same(next, this.saved)) {
        if (this.editing) this.outside = true;
        this.saved = next;
        // Undoing past someone else's change would silently drop it, so the history starts over.
        if (this.history.length || this.before.length) this.notice = docT()('own.layout.outside');
        this.history = [];
        this.before = [];
      }
    }
    // v25f (D-20261108-10): the Board is a modal now, never a centre tab; a saved centre Board goes and the modal opens.
    const unboarded = !f.error && !this.editing ? dropCentreBoard(this.saved) : null;
    if (unboarded) {
      this.boardMoved = true;
      void this.write(unboarded).catch(() => {}); // a failed write tries again on the next load
    }
    this.emit();
  }

  private async write(l: Layout) {
    this.saved = l;
    this.emit();
    try {
      await this.persist(l);
      this.saveError = null;
    } catch (e) {
      this.saveError = rawError(e);
      throw new Error(this.saveError);
    } finally {
      this.emit();
    }
  }

  /** Applies one action; outside edit mode it is saved at once. Returns the command text it ran. */
  async run(op: Op, measure?: Measure): Promise<string> {
    const cur = this.current;
    let next: Layout;
    if (op.op === 'undo') {
      const prev = this.history.at(-1);
      if (!prev) throw new OwnWords(`nothing to undo (up to ${HISTORY} steps)`);
      next = prev;
      this.history = this.history.slice(0, -1);
    } else {
      try {
        next = apply(cur, op, measure);
      } catch (e) {
        throw new OwnWords(rawError(e)); // the model's refusals are the window's own words
      }
      // rc2b-fb (needs 106: the window frame keeps the centre chat): the window refuses the step that takes away the last
      // terminal, the zone that shows a session's chat. The model (`apply`, the CLI's parse) stays permissive.
      if (centre(cur) && !centre(next)) throw new OwnWords(this.say('shell.centreStays'));
      this.history = [...this.history, cur].slice(-HISTORY);
    }
    this.echo = format(op);
    this.notice = '';
    if (this.draft) {
      this.draft = next;
      this.emit();
    } else await this.write(next);
    return this.echo;
  }

  /** Replaces the whole arrangement in one history step (a preset, A23). */
  async set(layout: Layout, echo: string) {
    const cur = this.current;
    const next = structuredClone(layout);
    this.history = [...this.history, cur].slice(-HISTORY);
    this.echo = echo;
    this.notice = '';
    if (this.draft) {
      this.draft = next;
      this.emit();
    } else await this.write(next);
  }

  edit() {
    if (this.editing) return;
    this.draft = structuredClone(this.saved);
    this.before = this.history;
    this.outside = false;
    this.echo = '';
    this.emit();
  }
  async done() {
    const d = this.draft;
    if (!d) return;
    this.draft = null;
    this.outside = false;
    await this.write(d);
  }
  cancel() {
    if (!this.draft) return;
    this.draft = null;
    this.history = this.before;
    this.outside = false;
    this.emit();
  }
}
