// A node test that needs the window's language sets a stub `document` on the worker's global. The stub must not outlive
// the test, or a later spec in the same worker (settings-search-all-languages loads the feature pages) meets a document
// with no createElement. A spec that calls `stubLang` also registers `test.afterEach(restoreDocument)`.
type G = { document?: unknown };
let saved: { had: boolean; before: unknown } | undefined;

export function stubLang(lang = 'en') {
  const g = globalThis as G;
  saved ??= { had: Object.prototype.hasOwnProperty.call(g, 'document'), before: g.document };
  g.document = { documentElement: { lang } };
}

export function restoreDocument() {
  if (!saved) return;
  const g = globalThis as G;
  if (saved.had) g.document = saved.before;
  else delete g.document;
  saved = undefined;
}

/** True when a test left a stub `document` (one without createElement) on the worker's global. */
export function stubLeft() {
  const d = (globalThis as G).document;
  return d !== undefined && typeof (d as { createElement?: unknown }).createElement !== 'function';
}
