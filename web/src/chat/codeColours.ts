// Syntax colours of a Markdown code block: the Files viewer's highlighter, painted with the CSS Custom Highlight API.
// The block's DOM never changes, so its height, line breaks, copied text and a selection inside it stay as they are.
import { useLayoutEffect, type RefObject } from 'react';

/** Longest block that gets colours, in characters: tokenising runs on the UI thread. */
export const MAX_BLOCK = 20_000;

/** Whether the block at `from`..`to` of a Markdown `source` can still grow: its fence is open and nothing follows it.
 *  `text`: the block's code. The closing fence is a line of the block that is not in its code: a line that only looks
 *  like one (indented by four, or quoted) is code. */
export function isOpen(source: string, from: number, to: number, text: string): boolean {
  const block = source.slice(from, to).trimEnd();
  const mark = /^(`{3,}|~{3,})/.exec(block)?.[1];
  if (!mark || source.slice(to).trim()) return false;
  const end = new RegExp(`(^|\\n)[ \\t>]*${mark}${mark[0]}*$`);
  const lines = (s: string) => s.split('\n').length;
  return !end.test(block) || lines(block) - lines(text) < 2;
}

/** Colours the text of `pre` once `ready`, when it comes near the view. `lang`: the fence's language word. */
export function useCodeColours(pre: RefObject<HTMLPreElement | null>, text: string, lang: string, ready: boolean) {
  // A layout effect: its cleanup runs in the commit that changes the text, so late spans never meet newer words.
  useLayoutEffect(() => {
    const el = pre.current;
    if (!el || !ready || text.length > MAX_BLOCK) return;
    let live = true;
    let undo = () => {};
    const paint = async () => {
      const { highlightAs } = await import('../files/highlight');
      const spans = live ? await highlightAs(text, lang) : [];
      const node = el.querySelector('code')?.firstChild;
      if (!live || !node) return;
      const drawn = spans.map((s) => {
        const role = s.color.slice('var(--'.length, -1); // syn-keyword: the name chat.css colours
        const all = CSS.highlights.get(role) ?? new Highlight();
        CSS.highlights.set(role, all);
        // Static: a live Range would be updated on every change of the page's text.
        const range = new StaticRange({ startContainer: node, startOffset: s.from, endContainer: node, endOffset: s.to });
        all.add(range);
        return () => all.delete(range);
      });
      undo = () => drawn.forEach((d) => d());
    };
    // The chat's scroller as root, or its clipping would hide the margin (images/Thumbnail.tsx does the same).
    const io = new IntersectionObserver(
      (seen) => {
        if (!seen.some((e) => e.isIntersecting)) return;
        io.disconnect();
        void paint().catch(() => {}); // Plain text stays readable when a grammar fails to load.
      },
      { root: el.closest('.cscroll'), rootMargin: '400px' },
    );
    io.observe(el);
    return () => {
      live = false;
      io.disconnect();
      undo();
    };
  }, [pre, text, lang, ready]);
}
