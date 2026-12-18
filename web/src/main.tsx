import type { ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { App } from './App';
import { CoreClient, waitForBoot } from './api';
import { CrashGuard, CrashScreen, testCrash } from './CrashScreen';
import { BrowserApp } from './pairing/BrowserApp';
import { Pairing } from './pairing/Pairing';
import { isBrowserRole, storedToken } from './pairing/boot';
import { syncBreathing } from './stateDot';
import { loadLocale, resolveLanguage } from './i18n';
import { KEY, parse } from './settings';
import './tokens.css';
import './book-tokens.css'; // the design book's roles over tokens.css (docs/design/design-book)
import './light-glass.css';
import './styles.css';
import './layout.css';
import './keys.css';
import './chrome.css';
import './widget-quiet.css'; // ticket 1041 lane 7b: quiet buttons and fields inside the widgets
import './hands/TccWarningRow.css';

syncBreathing();
/** The UI language's catalogue, loaded while the boot hand-off runs and before the first draw, so the window never shows English first
 *  (English is bundled: nothing to wait for). A paired browser follows its own language (ticket 528), the window its saved choice. */
const savedLanguage = () => {
  try {
    return parse(localStorage.getItem(KEY)).settings.language; // parse, not load: load may write a backup
  } catch {
    return 'system' as const;
  }
};
const localeReady = loadLocale(resolveLanguage(isBrowserRole() ? 'system' : savedLanguage(), navigator.language));
let root: Root | undefined;
// S3: every root draw sits in CrashGuard, so a throw while drawing shows the crash screen, not a white window.
const draw = (node: ReactNode) => (root ??= createRoot(document.getElementById('root')!)).render(<CrashGuard>{node}</CrashGuard>);

// V2.5-15: served by the core's browser listener, the page is the browser role: watch and answer, or pair first.
const first: Promise<ReactNode> = isBrowserRole()
  ? Promise.resolve().then(() => {
      const token = storedToken();
      return token ? <BrowserApp core={new CoreClient({ port: Number(location.port), token, browser: true })} /> : <Pairing />;
    })
  : waitForBoot().then((boot) => {
      testCrash('boot');
      const core = new CoreClient(boot);
      core.preconnect(); // the first snapshot comes while the window draws
      return <App core={core} boot={boot} />;
    });
// A throw before the first draw (the boot hand-off, a client that cannot be made) gets the same screen.
// The locale chunk loads while the boot hand-off runs; the first draw waits for both.
void Promise.all([first, localeReady]).then(([node]) => draw(node)).catch((error: unknown) => {
  console.error(error);
  draw(<CrashScreen error={error} />);
});
