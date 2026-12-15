// The Korean-window scan (ticket 492), shared: every English word in a visible text node, placeholder or selected
// option under the window, with the text it came from. Product names, commands and code are kept out.
import type { Page } from '@playwright/test';
import { EN, TABLES } from '../i18n-tables';

// Ticket 513: `makeT` shows the key when no table has the line, so a missing line looks like `shell.tree.card`. A token of
// two or more dotted words (hyphens allowed after the first) whose first word is a catalogue area is such a key: a fault.
// A host or file name that starts with an area word (`chat.openai.com`, `git.config.lock`) ends in a domain suffix or a
// file extension, and is not one, unless it is a declared key itself (`about.section.app`, `usage.reset.log`).
const NOT_KEY = /\.(?:com|org|net|io|dev|app|ai|co|uk|kr|jp|cn|tw|edu|gov|lock|json|toml|ts|tsx|js|jsx|mjs|md|txt|sh|rs|css|html|yml|yaml|log|png|svg|jpg)$/i;

// Product and agent names, key names, units, acronyms and the fixture's own names (project, branch, file) stay as they are.
const KEEP = /^(Nunchiro|Claude|Codex|Aider|Gemini|Cursor|Grok|OpenCode|Opus|Sonnet|Haiku|Fable|GPT|Git|GitHub|PR|Diff|ACP|SSH|CLI|macOS|Mac|Finder|EDITOR|Esc|Tab|Enter|Return|Space|Shift|Option|Control|Ctrl|Cmd|UTF|KB|MB|MCP|CDN|OSC|http|demo|main|src|login|claude|codex|shell|low|medium|high|xhigh|xHigh|max|ultra)$/;

/**
 * English-first fallback matchers for keys present in `en` but absent from `locale`.
 * Placeholder-only templates (no fixed Latin text, e.g. `{name}`, `{n} {state}`) are skipped so
 * they cannot exempt arbitrary lines; templates with placeholders capture them so placeholder
 * values are still scanned.
 * Note: DOM text scanning cannot distinguish which key produced a rendered string, so if a new
 * English-only key shares identical text with a translated key, that exact text is exempt until translated.
 */
export function untranslatedFallbackPatterns(
  en: Record<string, string>,
  locale: Record<string, string> | undefined,
): RegExp[] {
  const table = locale ?? {};
  return Object.entries(en)
    .filter(([k, v]) => !(k in table) && /[A-Za-z]/.test(v.replace(/\{[^}]+\}/g, '')))
    .map(([, v]) => new RegExp(`^${v.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\\\{[^}]+\\\}/g, '(.+)')}$`));
}

/**
 * Strip the fixed English text of the most specific matching untranslated fallback template,
 * returning only captured placeholder values (or the original text when no template matches).
 */
export function stripUntranslatedFallback(text: string, fallbacks: readonly RegExp[]): string {
  const trimmed = text.trim();
  let best: string | null = null;
  for (const re of fallbacks) {
    const m = re.exec(trimmed);
    if (!m) continue;
    const captured = m.slice(1).join(' ');
    if (best === null || captured.length < best.length) best = captured;
  }
  return best ?? trimmed;
}

export function scanKoreanEnglish(
  entries: readonly { text: string; from: string }[],
  tables: { en: Record<string, string>; locale?: Record<string, string> } = { en: EN, locale: TABLES.ko },
): string[] {
  const keys = Object.keys(tables.en);
  const declared = new Set(keys);
  const areas = new Set(keys.map((k) => k.split('.')[0]));
  const fallbacks = untranslatedFallbackPatterns(tables.en, tables.locale);
  const out: string[] = [];
  for (const { text, from } of entries) {
    for (const w of text.split(/\s+/)) {
      const k = w.replace(/^[^A-Za-z]+|[^\w]+$/g, '');
      // Ticket 521: a version (`0.9.0-rc.2`, whose tail `rc.2` looks like a key) or a `board.v2` name is not a key.
      if (/^[\d-]/.test(w.replace(/^[^\w-]+/, '')) || /\.v\d+$/.test(k)) continue;
      if (declared.has(k) || (/^[A-Za-z]\w*(?:\.[A-Za-z0-9][\w-]*)+$/.test(k) && areas.has(k.split('.')[0]) && !NOT_KEY.test(k))) {
        out.push(`${k} (${from.trim().slice(0, 60)})`);
      }
    }
    const remaining = stripUntranslatedFallback(text, fallbacks);
    // A path, a file name or a variable is code, the same in every language.
    const plain = remaining.replace(/\S*[/.~$=#_@]\S*/g, ' ');
    for (const w of plain.match(/[A-Za-z][A-Za-z’'-]*[A-Za-z]/g) ?? []) if (w.length > 2) out.push(`${w} (${from.trim().slice(0, 60)})`);
  }
  return out.filter((w) => !KEEP.test(w.split(' (')[0]));
}

/** Every English word in a visible text node or placeholder under the window, with the text it came from. */
export async function english(page: Page): Promise<string[]> {
  const entries = await page.evaluate(() => {
    const out: { text: string; from: string }[] = [];
    // Agent output (the chat transcript, the terminal), code (a patch, file paths, keys) and the session's own name are content.
    const SKIP = 'code, kbd, .kbd, .mono, .xterm, .term, .clist, .dcode, .dpath, .sr, script, style, [aria-hidden="true"]';
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const el = n.parentElement!;
      if (!el.checkVisibility?.() || el.closest(SKIP)) continue;
      out.push({ text: n.textContent ?? '', from: n.textContent ?? '' });
    }
    for (const el of document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input[placeholder], textarea[placeholder]')) {
      if (el.checkVisibility?.() && !el.closest(SKIP)) out.push({ text: el.placeholder, from: `placeholder: ${el.placeholder}` });
    }
    for (const el of document.querySelectorAll<HTMLSelectElement>('select')) {
      const o = el.selectedOptions[0];
      if (o && el.checkVisibility?.() && !el.closest(SKIP)) out.push({ text: o.text, from: `select: ${o.text}` });
    }
    return out;
  });
  return scanKoreanEnglish(entries);
}

