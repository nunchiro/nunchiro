// Mechanical Settings rail-title lint helper: extracts the live English rail titles from NAV + i18n/features and checks
// that every user-facing `Settings > <Title>` reference across web, Rust, and guides names a live rail page.
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { NAV } from '../src/features/builtin';
import { EN } from './i18n-tables';

export interface RailTitleHit {
  file: string;
  line: number;
  raw: string;
  segment: string;
}

const SETTINGS_REF_RE = /(?<![<\w])(?<!System\s)(?<!macOS\s)\bSettings\s+(?:>|›|→|->|&gt;|&rsaquo;)\s+([^\n"'`)\]<>;:·—?!]+)/g;

// Words that naturally continue an English clause right after a live rail title without forming a different page title
// (e.g. "Settings > Machines shows the command", "Settings > Permissions & Approvals and its lock").
const CLAUSE_CONTINUATIONS = new Set([
  'and',
  'or',
  'for',
  'to',
  'shows',
  'show',
  'keeps',
  'keep',
  'first',
  'is',
  'are',
  'was',
  'were',
  'has',
  'have',
  'can',
  'will',
  'may',
  'where',
  'when',
  'with',
  'on',
  'in',
  'at',
  'from',
  'then',
  'so',
  'but',
  'if',
  'as',
  'that',
  'which',
  'instead',
  'before',
  'after',
  'until',
  'unless',
  'while',
  'without',
  'lists',
  'list',
  'opens',
  'open',
  'sets',
  'set',
  'uses',
  'use',
  'lets',
  'let',
  'gives',
  'give',
  'holds',
  'hold',
  'tells',
  'tell',
  'asks',
  'ask',
]);

/** Walks `dir` recursively and returns all files matching one of `exts`. */
function walkFiles(dir: string, exts: readonly string[]): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walkFiles(full, exts));
    else if (exts.some((ext) => entry.name.endsWith(ext))) out.push(full);
  }
  return out.sort();
}

/** Extracts the `registerSettingsPage({ ... })` English title for a feature page id without a `settings.page.<id>` key. */
function registeredFeatureTitle(featuresDir: string, pageId: string): string | null {
  for (const file of walkFiles(featuresDir, ['.tsx'])) {
    const src = readFileSync(file, 'utf8');
    const hasConstId = new RegExp(`\\bconst\\s+PAGE\\s*=\\s*['"]${pageId}['"]`).test(src);
    const callIdx = src.indexOf('registerSettingsPage(');
    if (callIdx === -1) continue;
    const block = src.slice(callIdx, callIdx + 600);
    const matchesId =
      new RegExp(`\\bid\\s*:\\s*['"]${pageId}['"]`).test(block) ||
      (hasConstId && /\bid\s*:\s*PAGE\b/.test(block));
    if (!matchesId) continue;

    const wordMatch = block.match(/get\s+title\s*\(\)\s*\{\s*return\s+word\(\s*['"]([^'"]+)['"]\s*\)/);
    if (wordMatch) {
      const val = (EN as Record<string, string>)[wordMatch[1]];
      if (val) return val;
    }
    const literalMatch = block.match(/\btitle\s*:\s*['"]([^'"]+)['"]/);
    if (literalMatch) return literalMatch[1];
  }
  return null;
}

/** Returns the live English Settings rail titles directly from `NAV`, `EN`, and `web/src/features/*.tsx`. */
export function liveRailTitles(repoRoot: string): Map<string, string> {
  const featuresDir = join(repoRoot, 'web/src/features');
  const ids = [...new Set(Object.values(NAV).flat())];
  const titles = new Map<string, string>();
  const enTable = EN as Record<string, string>;
  for (const id of ids) {
    const key = `settings.page.${id}`;
    const title = Object.hasOwn(enTable, key) ? enTable[key] : registeredFeatureTitle(featuresDir, id);
    if (!title) throw new Error(`Could not resolve live English rail title for Settings page "${id}"`);
    titles.set(id, title);
  }
  return titles;
}

const REGEX_PREV_RE = /(?:^|[\s([{:;,=!?&|+\-~^*/%<>]|\b(?:return|case|throw|in|of|typeof|void|delete|yield|await|new))$/;

/** Strips TS/TSX `//` and `/* ... * /` comments while keeping string literals, regexes, and line numbers intact. */
export function stripTsComments(src: string): string {
  let out = '';
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    const next = src[i + 1];
    if (c === '"' || c === "'" || c === '`') {
      const quote = c;
      out += c;
      i++;
      while (i < src.length) {
        const ch = src[i];
        out += ch;
        i++;
        if (ch === '\\' && i < src.length) {
          out += src[i];
          i++;
        } else if (ch === quote) {
          break;
        }
      }
    } else if (c === '/' && next === '/') {
      while (i < src.length && src[i] !== '\n') {
        out += ' ';
        i++;
      }
    } else if (c === '/' && next === '*') {
      out += '  ';
      i += 2;
      while (i < src.length && !(src[i] === '*' && src[i + 1] === '/')) {
        out += src[i] === '\n' ? '\n' : ' ';
        i++;
      }
      if (i < src.length) {
        out += '  ';
        i += 2;
      }
    } else if (c === '/' && REGEX_PREV_RE.test(out.trimEnd())) {
      out += c;
      i++;
      let inClass = false;
      while (i < src.length && src[i] !== '\n') {
        const ch = src[i];
        out += ch;
        i++;
        if (ch === '\\' && i < src.length) {
          out += src[i];
          i++;
        } else if (ch === '[') {
          inClass = true;
        } else if (ch === ']') {
          inClass = false;
        } else if (ch === '/' && !inClass) {
          break;
        }
      }
    } else {
      out += c;
      i++;
    }
  }
  return out;
}

const RUST_CHAR_RE = /^b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'\n])'/;

/** Strips Rust `//` and nested `/* ... * /` comments while keeping normal/raw strings, char literals, and line numbers intact. */
export function stripRustComments(src: string): string {
  let out = '';
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    const next = src[i + 1];
    if ((c === "'" || (c === 'b' && next === "'")) && (i === 0 || c === "'" || !/[A-Za-z0-9_]/.test(src[i - 1]))) {
      const charMatch = RUST_CHAR_RE.exec(src.slice(i, i + 16));
      if (charMatch) {
        out += charMatch[0];
        i += charMatch[0].length;
        continue;
      }
    }
    if ((c === 'r' || (c === 'b' && next === 'r')) && (i === 0 || !/[A-Za-z0-9_]/.test(src[i - 1]))) {
      const start = i;
      let j = c === 'b' ? i + 2 : i + 1;
      let hashes = 0;
      while (src[j] === '#') {
        hashes++;
        j++;
      }
      if (src[j] === '"') {
        const close = `"${'#'.repeat(hashes)}`;
        const endIdx = src.indexOf(close, j + 1);
        const stop = endIdx === -1 ? src.length : endIdx + close.length;
        out += src.slice(start, stop);
        i = stop;
        continue;
      }
    }
    if (c === '"') {
      out += c;
      i++;
      while (i < src.length) {
        const ch = src[i];
        out += ch;
        i++;
        if (ch === '\\' && i < src.length) {
          out += src[i];
          i++;
        } else if (ch === '"') {
          break;
        }
      }
    } else if (c === '/' && next === '/') {
      while (i < src.length && src[i] !== '\n') {
        out += ' ';
        i++;
      }
    } else if (c === '/' && next === '*') {
      let depth = 1;
      out += '  ';
      i += 2;
      while (i < src.length && depth > 0) {
        if (src[i] === '/' && src[i + 1] === '*') {
          depth++;
          out += '  ';
          i += 2;
        } else if (src[i] === '*' && src[i + 1] === '/') {
          depth--;
          out += '  ';
          i += 2;
        } else {
          out += src[i] === '\n' ? '\n' : ' ';
          i++;
        }
      }
    } else {
      out += c;
      i++;
    }
  }
  return out;
}

/** Strips TOML `# ...` comments outside quoted strings while keeping line numbers intact. */
function stripTomlComments(src: string): string {
  return src
    .split('\n')
    .map((line) => {
      let inDouble = false;
      let inSingle = false;
      for (let i = 0; i < line.length; i++) {
        const ch = line[i];
        if (ch === '\\' && inDouble) {
          i++;
          continue;
        }
        if (ch === '"' && !inSingle) inDouble = !inDouble;
        else if (ch === "'" && !inDouble) inSingle = !inSingle;
        else if (ch === '#' && !inDouble && !inSingle) return line.slice(0, i);
      }
      return line;
    })
    .join('\n');
}

/** Extracts the first `<Title>` segment before any sub-path separator or punctuation delimiter. */
function extractTitleSegment(rawTail: string): string {
  const cut = rawTail.split(/\s*(?:>|›|→|->|&gt;|&rsaquo;|[.,(])\s*/)[0] ?? '';
  return cut.trim();
}

/** Returns true when `segment` is a live rail title or starts with one followed by a natural clause continuation. */
export function matchesLiveTitle(segment: string, sortedLiveTitles: readonly string[]): boolean {
  if (!segment) return false;
  for (const title of sortedLiveTitles) {
    if (segment === title) return true;
    if (segment.startsWith(title) && segment[title.length] === ' ') {
      const rest = segment.slice(title.length + 1).trim();
      const firstWord = rest.split(/\s+/)[0] ?? '';
      if (CLAUSE_CONTINUATIONS.has(firstWord)) return true;
    }
  }
  return false;
}

/** Scans a single text buffer (already comment-stripped for code files) and returns any stale rail-title hits. */
export function findStaleRailTitlesInText(file: string, text: string, liveSet: ReadonlySet<string>): RailTitleHit[] {
  const sorted = [...liveSet].sort((a, b) => b.length - a.length);
  const bad: RailTitleHit[] = [];
  const lines = text.split('\n');
  lines.forEach((line, idx) => {
    SETTINGS_REF_RE.lastIndex = 0;
    let m: RegExpExecArray | null;
    while ((m = SETTINGS_REF_RE.exec(line)) !== null) {
      const segment = extractTitleSegment(m[1]);
      if (!segment) continue;
      if (!matchesLiveTitle(segment, sorted)) {
        bad.push({ file, line: idx + 1, raw: m[0].trim(), segment });
      }
    }
  });
  return bad;
}

/** Scans web/src, crates/nunchiro-core/src, crates/nunchiro/src, and crates/nunchiro/guides for stale rail titles. */
export function scanRepoForStaleRailTitles(repoRoot: string): RailTitleHit[] {
  const liveSet = new Set(liveRailTitles(repoRoot).values());
  const targets: { dir: string; exts: readonly string[]; strip: (s: string) => string }[] = [
    { dir: 'web/src', exts: ['.ts', '.tsx'], strip: stripTsComments },
    { dir: 'crates/nunchiro-core/src', exts: ['.rs'], strip: stripRustComments },
    { dir: 'crates/nunchiro/src', exts: ['.rs'], strip: stripRustComments },
    { dir: 'crates/nunchiro/guides', exts: ['.md'], strip: (s) => s },
    { dir: 'crates/nunchiro/guides', exts: ['.toml'], strip: stripTomlComments },
  ];
  const bad: RailTitleHit[] = [];
  for (const t of targets) {
    for (const full of walkFiles(join(repoRoot, t.dir), t.exts)) {
      const rel = relative(repoRoot, full);
      const text = t.strip(readFileSync(full, 'utf8'));
      bad.push(...findStaleRailTitlesInText(rel, text, liveSet));
    }
  }
  return bad;
}
