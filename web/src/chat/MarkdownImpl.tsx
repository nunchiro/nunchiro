// Lazy-loaded Markdown + KaTeX renderer (split out of Rows.tsx so react-markdown, remark/rehype and KaTeX JS+CSS stay off the startup critical path).
import { useMemo } from 'react';
import Markdown, { type Components, type Options } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { remarkCjkStrong } from './cjk-strong'; // ticket 1065
import remarkMath from 'remark-math'; // ticket 258: math in chat, behind Settings > Appearance > Math in chat
import rehypeKatex from 'rehype-katex';
import 'katex/dist/katex.min.css'; // bundled with its fonts: no CDN, and nothing new in font-src

// Agent text: KaTeX keeps `trust: false` (no \href, \url, \htmlId…: they render as text) and react-markdown still
// escapes raw HTML, so math adds no live link and no markup of the agent's own. `maxSize` caps user sizes (\rule, \hspace)
// at 10em; chat.css clips what is still pushed out.
const KATEX: NonNullable<Options['rehypePlugins']>[number] = [rehypeKatex, { trust: false, strict: 'ignore', throwOnError: false, maxSize: 10 }];
const WITH_MATH = { remark: [remarkGfm, remarkCjkStrong, remarkMath], rehype: [KATEX] };
const PLAIN = { remark: [remarkGfm, remarkCjkStrong], rehype: [] };

export default function MarkdownImpl({ text, math, components }: { text: string; math: boolean; components: Components }) {
  const plugins = math ? WITH_MATH : PLAIN;
  // Re-parsed only when the text or the plugin set changes, not on every feature write.
  return useMemo(
    () => (
      <Markdown remarkPlugins={plugins.remark} rehypePlugins={plugins.rehype} components={components}>
        {text}
      </Markdown>
    ),
    [text, plugins, components],
  );
}
