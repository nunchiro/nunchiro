import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';

// NUNCHIRO_WEB_PORT moves the loopback port when 4173 is taken (another checkout's preview).
const port = Number(process.env.NUNCHIRO_WEB_PORT ?? 4173);

/** V2.5-34l (ticket 181, 262): the short sha the About page shows, fixed at build time. NUNCHIRO_BUILD_SHA when it is a hex
 *  sha, else the git files of the checkout at `root` itself (read, no child process; a parent folder's .git, such as a
 *  dotfiles repo in $HOME, is never read), else "dev". A dirty tree is not detected. */
export function buildSha(root: string, env: Record<string, string | undefined>): string {
  const given = env.NUNCHIRO_BUILD_SHA?.trim().toLowerCase();
  if (given && /^[0-9a-f]{7,64}$/.test(given)) return given.slice(0, 7);
  try {
    return gitHead(root)?.slice(0, 7) ?? 'dev';
  } catch {
    return 'dev';
  }
}

function gitHead(root: string): string | null {
  const read = (f: string) => fs.readFileSync(f, 'utf8').trim();
  const sha = (s: string | undefined) => (s && /^[0-9a-f]{40}([0-9a-f]{24})?$/.test(s) ? s : null);
  const dir = path.resolve(root);
  if (!fs.existsSync(path.join(dir, '.git'))) return null;
  // A worktree's `.git` is a file naming its own git folder; branch refs live in the common folder it names.
  let git = path.join(dir, '.git');
  if (fs.statSync(git).isFile()) git = path.resolve(dir, /^gitdir: (.+)$/m.exec(read(git))?.[1] ?? '');
  const common = fs.existsSync(path.join(git, 'commondir')) ? path.resolve(git, read(path.join(git, 'commondir'))) : git;
  const head = read(path.join(git, 'HEAD'));
  const ref = /^ref: (refs\/\S+)$/.exec(head)?.[1];
  if (!ref) return sha(head);
  for (const d of [git, common]) if (fs.existsSync(path.join(d, ref))) return sha(read(path.join(d, ref)));
  const packed = path.join(common, 'packed-refs');
  if (!fs.existsSync(packed)) return null;
  return sha(read(packed).split('\n').find((l) => l.endsWith(` ${ref}`))?.split(' ')[0]);
}

const LANGS = ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt'];
const VIRTUAL = '\0virtual:i18n/';

/** Per-language catalogues, merged at build time: `virtual:i18n/<lang>` is one flat `{ key: text }` table holding that language's rows
 *  from every src/i18n/areas file and nothing else (no other language, no unrelated export), so each chunk costs only its own text.
 *  The area files are loaded by Node itself (they have no imports), and the table is read by the rule `mergeAreas` (i18n/index.ts)
 *  uses: the area's `<lang>` export, else the one without its hyphen (`zhHans` for `zh-Hans`). The duplicate-key and
 *  "not an English key" errors of `mergeAreas` are raised here too, so a build never ships a table the tests would reject. */
export function i18nLocales(): Plugin {
  const dir = fileURLToPath(new URL('./src/i18n/areas', import.meta.url));
  let dev = false;
  const loaded = new Map<string, { mtime: number; mod: Record<string, Record<string, string> | undefined> }>();
  /** An area file's exports. In dev the mtime is in the URL, so Node loads an edited file afresh (its module cache is by URL). */
  async function area(file: string) {
    const mtime = fs.statSync(file).mtimeMs;
    const seen = loaded.get(file);
    if (seen?.mtime === mtime) return seen.mod;
    const mod = (await import(`${pathToFileURL(file).href}${dev ? `?t=${mtime}` : ''}`)) as Record<string, Record<string, string> | undefined>;
    loaded.set(file, { mtime, mod });
    return mod;
  }
  const areaFiles = () =>
    fs
      .readdirSync(dir)
      .filter((f) => f.endsWith('.ts'))
      .sort((a, b) => a.localeCompare(b));
  return {
    name: 'nunchiro-i18n-locales',
    configResolved: (config) => void (dev = config.command === 'serve'),
    resolveId: (id) => (id.startsWith('virtual:i18n/') ? `\0${id}` : null),
    async load(id) {
      if (!id.startsWith(VIRTUAL)) return null;
      const lang = id.slice(VIRTUAL.length);
      if (!LANGS.includes(lang)) throw new Error(`virtual:i18n/${lang}: not a UI language`);
      const table: Record<string, string> = {};
      const owner: Record<string, string> = {};
      for (const f of areaFiles()) {
        const file = path.join(dir, f);
        this.addWatchFile(file);
        const mod = await area(file);
        const english = mod.en ?? {};
        if (lang === 'en') {
          for (const [key, text] of Object.entries(english)) {
            if (key in table) throw new Error(`i18n key "${key}" defined twice: ${owner[key]} and ./areas/${f}`);
            table[key] = text;
            owner[key] = `./areas/${f}`;
          }
          continue;
        }
        for (const [key, text] of Object.entries(mod[lang] ?? mod[lang.replace('-', '')] ?? {})) {
          if (!(key in english)) throw new Error(`i18n key "${key}" in ./areas/${f} (${lang}) is not one of its English keys`);
          table[key] = text;
        }
      }
      // JSON.parse of one string is cheaper for the engine to parse than the same object literal, and keeps the bundler's hands off the keys.
      return `export default JSON.parse(${JSON.stringify(JSON.stringify(table))});\n`;
    },
    configureServer(server) {
      // An edit to an area file (or a new or removed one) rebuilds every catalogue: the tables are merged into TABLES at load, so the page reloads.
      const stale = (file: string) => {
        if (path.dirname(file) !== dir || !file.endsWith('.ts')) return;
        for (const lang of LANGS) {
          const mod = server.moduleGraph.getModuleById(`${VIRTUAL}${lang}`);
          if (mod) server.moduleGraph.invalidateModule(mod);
        }
        server.hot.send({ type: 'full-reload' });
      };
      server.watcher.add(dir);
      for (const event of ['add', 'change', 'unlink'] as const) server.watcher.on(event, stale);
    },
  };
}

// Match the roster's face.json hashes without fetching every portrait when the dialog opens.
const avatars = fileURLToPath(new URL('./src/bots/avatars/', import.meta.url));
const portraitHashes = Object.fromEntries(fs.readdirSync(avatars).filter((file) => file.endsWith('.png')).map((file) => [
  path.basename(file, '.png'), createHash('sha256').update(fs.readFileSync(path.join(avatars, file))).digest('hex'),
]));

export default defineConfig({
  plugins: [react(), i18nLocales()],
  define: {
    __PORTRAIT_HASHES__: JSON.stringify(portraitHashes),
    __NUNCHIRO_BUILD__: JSON.stringify(buildSha(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'), process.env)),
  },
  // Tauri serves the built files; the dev server is loopback only.
  server: { host: '127.0.0.1', port, strictPort: true },
  preview: { host: '127.0.0.1', port, strictPort: true },
  // NUNCHIRO_COVERAGE=1 (scripts/affected-specs.py gen): the instrumented run maps bundle ranges back to sources.
  // Fonts are never inlined as data: URLs: the window CSP has no font-src, so default-src 'self' would block them
  // (KaTeX_Size3 is under the 4 KiB inline limit).
  build: {
    outDir: 'dist',
    target: 'safari16',
    sourcemap: !!process.env.NUNCHIRO_COVERAGE,
    assetsInlineLimit: (file: string) => (/\.(woff2?|ttf|otf)$/.test(file) ? false : undefined),
  },
});
