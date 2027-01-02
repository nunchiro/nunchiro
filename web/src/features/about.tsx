// Ticket 262 (needs 197 G19 part a) and ticket 181 V2.5-34l: Settings > About, the last page of the Advanced group. It shows
// which build runs (app and core version, macOS, the short sha fixed at build time by vite.config.ts `buildSha`), copies
// that as one support line, lists THIRD_PARTY_NOTICES.md (imported at build time) with a search, and installs the
// `nunchiro` command (app/src-tauri/src/cli_install.rs). The page itself makes no outbound call.
// Built from final.html's builders through the row kit (`header`, `sec`, `row`, `btn`). The version row with Copy follows
// T3 Code's About row (apps/web/src/components/settings/SettingsPanels.tsx `AboutVersionTitle` row, idea only; MIT,
// Copyright (c) 2026 T3 Tools Inc.); the install states follow Orca (see cli_install.rs).
import { PLAIN } from '../plainText';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { PageContext } from './registry';
import { registerSettingsPage } from './registry';
import { Row, Sec, Switch, tilde, Why } from '../settings/shell/Row';
import { PageSummary } from '../settings/shell/PageActions';
import { ErrorDetails, plainError, rawError } from '../errors';
import { copyLater, copyText } from '../terminal/clipboard';
import { inApp } from '../settings/lifetime/tauri';
import { reveal } from '../files/open';
import { openExternal } from '../sandbox/link';
import { autoCheck, checkForUpdate, checkNow, hasUpdateFeed, rcUpdates, releaseDetails, type ReleaseInfo, updateSource, useInstall } from '../chrome/rcUpdate';
import { imeKey } from '../keys';
import { once } from '../once';
import { StorageReport } from './storage-report';

type T = PageContext['t'];
type Info = { app: string; core: string | null; macos: string | null; resources?: string | null };
type Cli = { state: 'not_installed' | 'installed' | 'stale' | 'old_copy' | 'conflict'; link: string; target: string | null; current: string | null; path_hint: string | null };

const RELEASE_TAG_PREFIX = 'https://github.com/nunchiro/nunchiro/releases/tag/v';
function safeReleaseUrl(raw: string | null | undefined): string | null {
  if (typeof raw !== 'string' || !raw.startsWith(RELEASE_TAG_PREFIX)) return null;
  const tag = raw.slice(RELEASE_TAG_PREFIX.length);
  if (!tag || !/^[0-9A-Za-z.-]+$/.test(tag) || tag.includes('..')) return null;
  return raw;
}

/** The app shell's About commands; none outside the app. */
async function call<R>(cmd: 'about_info' | 'cli_status' | 'cli_install' | 'diagnose_summary' | 'diagnose_bundle'): Promise<R | null> {
  if (!inApp()) return null;
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<R>(cmd);
}

const or = (v: string | null | undefined) => v || 'unknown';
/** "Nunchiro <app> · <sha>": the line the page shows. */
export const versionLine = (i: Info | null) => `Nunchiro ${or(i?.app)} · ${__NUNCHIRO_BUILD__}`;
/** The support line Copy writes; English on purpose, so a report reads the same in every language. */
export const supportLine = (i: Info | null) => `${versionLine(i)} (core ${or(i?.core)}, macOS ${or(i?.macos)})`;

// Read once when the window loads, so Copy writes at once: WebKit drops a clipboard write made after an awaited app call,
// once the click's user gesture is gone (the palette's timer still carries it).
let known: Info | null = null;
const loaded: Promise<Info | null> = call<Info>('about_info').then(
  (i) => (known = i),
  () => null,
);

/** Copies the support line (the page's Copy and the palette's "Copy build info"); false when the clipboard refused. */
export const copyBuildInfo = (): Promise<boolean> => copyText(supportLine(known));

export type DiagnosticsCopyResult = { ok: true } | { ok: false; error?: string };

/** Copies the redacted diagnostics summary (in-app via ClipboardItem promise so WKWebView keeps the user gesture;
 *  outside the app falls back to the build support line). Never throws. */
export function copyDiagnosticsSummary(): Promise<DiagnosticsCopyResult> {
  if (!inApp()) {
    return copyText(supportLine(known)).then((ok) => (ok ? { ok: true } : { ok: false }));
  }
  const text = call<string>('diagnose_summary').then((s) => {
    if (!s) throw new Error('empty diagnostics summary');
    return s;
  });
  return Promise.all([text, copyLater(text)]).then(
    ([, ok]) => (ok ? { ok: true } : { ok: false }),
    (e) => ({ ok: false, error: rawError(e) }),
  );
}

/** Writes a local redacted diagnostics bundle under `$NUNCHIRO_HOME/diagnose/` and returns its path. */
export async function saveDiagnosticsBundle(): Promise<string> {
  const dir = await call<string>('diagnose_bundle');
  if (!dir) throw new Error('diagnostics bundle requires the Nunchiro app');
  return dir;
}

/** The app menu's "About Nunchiro" (main.rs ABOUT_SCRIPT) sends this; useAppSettings opens the page. */
export const ABOUT_EVENT = 'nunchiro:about';

function useInfo() {
  const [info, setInfo] = useState<Info | null | undefined>(known ?? undefined);
  useEffect(() => void loaded.then(setInfo), []);
  return info;
}

function Version({ t }: { t: T }) {
  const info = useInfo(); // undefined while the app answers
  const [note, setNote] = useState<'' | 'copied' | 'failed'>('');
  useEffect(() => {
    if (!note) return;
    const id = setTimeout(() => setNote(''), 3000);
    return () => clearTimeout(id);
  }, [note]);
  const unknown = info === undefined ? '…' : t('about.unknown');
  return (
    <>
      <PageSummary parts={[[t('summary.version'), `${info?.app || unknown} · ${__NUNCHIRO_BUILD__}`]]} />
      <Row
        setting="buildInfo"
        label={
          <>
            {t('about.version')}
            <span className="mono sver">{`${info?.app || unknown} · ${__NUNCHIRO_BUILD__}`}</span>
          </>
        }
        desc={t('about.versionOf', { core: info?.core || unknown, macos: info?.macos || unknown })}
        control={
          <>
            {note && <span role="status">{t(note === 'copied' ? 'about.copied' : 'about.copyFailed')}</span>}
            <button className="btn" data-setting="buildInfo" aria-label={t('about.copyLabel')} onClick={() => void copyBuildInfo().then((ok) => setNote(ok ? 'copied' : 'failed'))}>
              {t('about.copy')}
            </button>
          </>
        }
      />
    </>
  );
}

/** The update controls: update folder, automatic check switch, sanitized release notes and link, manual check,
 *  and Install and restart. Builds that do not update themselves show the row with the check button off and the reason. */
function Updates({ t }: { t: T }) {
  const on = rcUpdates();
  const hasFeed = hasUpdateFeed();
  const [checking, setChecking] = useState(false);
  const [none, setNone] = useState(false);
  const [error, setError] = useState('');
  const [found, setFound] = useState<string | null>(null);
  const [details, setDetails] = useState<ReleaseInfo | null>(null);
  const [auto, setAuto] = useState<boolean | null>(null);
  const [autoBusy, setAutoBusy] = useState(false);
  const [folder, setFolder] = useState<string | null>(null); // null until the shell answers
  const [draft, setDraft] = useState('');
  const install = useInstall();
  const loadDetails = (v: string | null) => {
    if (!v) return setDetails(null);
    void releaseDetails().then(setDetails, () => setDetails(null));
  };
  const checkSeq = useRef(0);
  const check = (force = false) => {
    if (checking && !force) return;
    const seq = ++checkSeq.current;
    setChecking(true);
    setNone(false);
    setError('');
    void checkNow()
      .then(
        (v) => {
          if (seq !== checkSeq.current) return;
          setFound(v);
          setNone(!v);
          setError('');
          loadDetails(v);
        },
        (e) => {
          if (seq !== checkSeq.current) return;
          setError(e);
        },
      )
      .finally(() => {
        if (seq === checkSeq.current) setChecking(false);
      });
  };
  useEffect(() => {
    if (!on) return;
    let gone = false;
    let unlisten: (() => void) | undefined;
    void import('@tauri-apps/api/event').then(async ({ listen }) => {
      const off = await listen<string>('rc-update', (e) => {
        if (gone) return;
        setFound(e.payload);
        void releaseDetails().then((d) => !gone && setDetails(d), () => !gone && setDetails(null));
      });
      if (gone) off();
      else unlisten = off;
    });
    void updateSource().then((f) => !gone && (setFolder(f), setDraft(f)), (e) => !gone && setError(rawError(e)));
    void autoCheck().then(
      (enabled) => !gone && setAuto(enabled),
      (e) => !gone && (setAuto(false), setError(rawError(e))),
    );
    void checkForUpdate().then(
      (v) => {
        if (gone) return;
        setFound(v);
        if (v) void releaseDetails().then((d) => !gone && setDetails(d), () => !gone && setDetails(null));
      },
      () => {},
    );
    return () => {
      gone = true;
      unlisten?.();
    };
  }, [on]);
  const save = () => {
    if (folder === null || checking || draft.trim() === folder) return;
    void updateSource(draft).then(
      (f) => {
        checkSeq.current += 1;
        setFolder(f);
        setDraft(f);
        setFound(null);
        setDetails(null);
        setNone(false);
        setError('');
        if (f) check(true);
        else setChecking(false);
      },
      (e) => setError(rawError(e)),
    );
  };
  const toggleAuto = (next: boolean) => {
    if (auto === null || autoBusy) return;
    const prev = auto;
    setAuto(next);
    setAutoBusy(true);
    void autoCheck(next)
      .then(
        (saved) => (setAuto(saved), setError('')),
        (e) => (setAuto(prev), setError(rawError(e))),
      )
      .finally(() => setAutoBusy(false));
  };
  const release = found && details && details.version === found ? details : null;
  const notes = release?.notes ?? null;
  const releaseUrl = safeReleaseUrl(release?.url);
  const showFolder = !hasFeed || (folder !== null && folder !== '');
  const hasExtra = !!(notes || releaseUrl || showFolder);
  const failed = install.error ? t('selfUpdate.failed', { error: plainError(t, install.error) }) : error && t('rc.update.checkFailed', { error: plainError(t, error) });
  const desc = failed ? (
    <>
      {failed}
      <ErrorDetails t={t} details={install.error || error} />
    </>
  ) : install.ask ? (
    t(install.ask === 1 ? 'selfUpdate.workingOne' : 'selfUpdate.working', { n: install.ask })
  ) : checking ? (
    t('perms.checking')
  ) : found ? (
    t('selfUpdate.ready', { version: found })
  ) : !hasFeed && folder === '' ? (
    t('selfUpdate.off')
  ) : none ? (
    t('rc.update.none')
  ) : (
    t('about.updates.desc')
  );
  return (
    <>
      <Row
        setting="updates"
        top={on && hasExtra}
        label={t('about.updates')}
        desc={desc}
        why={!on && <Why id="why-updates" reason={t('about.updates.off')} />}
        extra={
          on && hasExtra && (
            <div style={{ display: 'grid', gap: 'var(--sp-8)' }}>
              {(notes || releaseUrl) && (
                <div className="sds" data-update-release style={{ display: 'grid', gap: 'var(--sp-4)' }}>
                  {notes && (
                    <>
                      <strong>{t('about.updates.notes')}</strong>
                      <div data-update-notes style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>
                        {notes}
                      </div>
                    </>
                  )}
                  {releaseUrl && (
                    <div>
                      <a
                        href={releaseUrl}
                        data-update-link
                        onClick={(e) => {
                          e.preventDefault();
                          void openExternal(releaseUrl);
                        }}
                      >
                        {t('about.updates.releaseLink')}
                      </a>
                    </div>
                  )}
                </div>
              )}
              {showFolder && (
                <label className="sds" style={{ display: 'grid', gap: 'var(--sp-4)' }}>
                  {t('selfUpdate.folderDesc')}
                  <input {...PLAIN} className="sinp mono" aria-label={t('selfUpdate.folder')} spellCheck={false} value={draft} disabled={folder === null || checking} onChange={(e) => setDraft(e.target.value)} onBlur={save} onKeyDown={(e) => (imeKey(e) ? e.key === 'Escape' && e.stopPropagation() : e.key === 'Enter' && save())} />
                </label>
              )}
            </div>
          )
        }
        control={
          found && install.ask ? (
            <>
              <button className="btn" onClick={once(() => install.install(true))}>
                {t('selfUpdate.yes')}
              </button>
              <button className="btn" onClick={install.notNow}>
                {t('rc.update.later')}
              </button>
            </>
          ) : found ? (
            <button className="btn" disabled={install.installing} aria-busy={install.installing || undefined} onClick={() => install.install()}>
              {t('selfUpdate.install')}
            </button>
          ) : (
            <button className="btn" disabled={!on || checking} aria-busy={checking || undefined} aria-describedby={on ? undefined : 'why-updates'} onClick={() => check()}>
              {t('about.updates.check')}
            </button>
          )
        }
      />
      {on && (
        <Row
          sub
          setting="autoUpdateCheck"
          label={t('about.updates.auto')}
          desc={t('about.updates.autoDesc')}
          control={<Switch checked={auto === true} disabled={auto === null || autoBusy} label={t('about.updates.auto')} setting="autoUpdateCheck" onChange={toggleAuto} />}
        />
      )}
    </>
  );
}

function CliInstall({ t }: { t: T }) {
  const [s, setS] = useState<Cli | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => void call<Cli>('cli_status').then(setS, (e) => setError(rawError(e))), []);
  const install = () => {
    setBusy(true);
    void call<Cli>('cli_install')
      .then((r) => (setS(r), setError('')), (e) => setError(rawError(e)))
      .finally(() => setBusy(false));
  };
  // Ticket 471: the home folder reads as ~, as everywhere else in the app.
  const link = tilde(s?.link ?? '~/.local/bin/nunchiro');
  // Outside the app, or an app that is not Nunchiro.app (the RC, a dev build): nothing to install from.
  const outside = !inApp() || (s !== null && !s.target);
  // Ticket 475: the two states Install cannot work in are a why line the button points at; neither has a fix the
  // window can run (another build, or a file only the person should move), so each says what to do.
  const why = outside ? t('about.cli.outside') : s?.state === 'conflict' ? t('about.cli.conflict', { link }) : null;
  const note = error ? (
    <div role="alert">
      {t('about.cli.failed', { error: plainError(t, error) })}
      <ErrorDetails t={t} details={error} />
    </div>
  ) : why ? (
    <p role={outside ? 'status' : 'alert'}>
      <Why id="why-cli" reason={why} />
    </p>
  ) : s?.state === 'stale' ? (
    // Look v34 S3-2: the state notes are hint lines in the card's muted description type (.sds), not body text.
    <p className="sds" role="status">{t('about.cli.stale', { link, current: tilde(s.current ?? '') })}</p>
  ) : s?.state === 'old_copy' ? (
    <p className="sds" role="status">{t('about.cli.oldcopy', { link })}</p>
  ) : s?.state === 'installed' ? (
    <p className="sds" role="status">{t('about.cli.installed', { link, target: tilde(s.current ?? s.target ?? '') })}</p>
  ) : null;
  const [before, after] = t('about.cli.desc', { cmd: '\0' }).split('\0'); // `nunchiro` as code, wherever the language puts it
  return (
    <Row
      setting="cliInstall"
      top={!!note || !!(s?.path_hint && !outside)}
      label={t('about.cli.row')}
      desc={
        <>
          {before}
          <code>nunchiro</code>
          {after}
        </>
      }
      extra={
        <>
          {note}
          {s?.path_hint && !outside && (
            <p className="sds">
              {t('about.cli.path')} <code>{s.path_hint}</code>
            </p>
          )}
        </>
      }
      control={
        <button className="btn" disabled={busy || outside || !s || s.state === 'conflict' || s.state === 'installed'} aria-busy={busy || (!s && !outside) || undefined} aria-describedby={why ? 'why-cli' : undefined} data-idle={s?.state === 'installed' || undefined} onClick={install}>
          {t(s?.state === 'stale' ? 'about.cli.update' : 'about.cli.install')}
        </button>
      }
    />
  );
}

/** Local-only redacted diagnostics summary copy and bundle export; never uploads or sends anything. */
function Diagnostics({ t }: { t: T }) {
  const app = inApp();
  const [copying, setCopying] = useState(false);
  const [copyNote, setCopyNote] = useState<'' | 'copied' | 'failed'>('');
  const [copyError, setCopyError] = useState('');
  const [saving, setSaving] = useState(false);
  const [bundlePath, setBundlePath] = useState('');
  const [bundleError, setBundleError] = useState('');
  const [revealError, setRevealError] = useState('');
  useEffect(() => {
    if (copyNote !== 'copied') return;
    const id = setTimeout(() => setCopyNote(''), 3000);
    return () => clearTimeout(id);
  }, [copyNote]);
  const copy = () => {
    setCopying(true);
    setCopyNote('');
    setCopyError('');
    void copyDiagnosticsSummary()
      .then((res) => {
        if (res.ok) {
          setCopyNote('copied');
        } else if (res.error) {
          setCopyError(res.error);
        } else {
          setCopyNote('failed');
        }
      })
      .finally(() => setCopying(false));
  };
  const save = () => {
    setSaving(true);
    setBundleError('');
    setRevealError('');
    void saveDiagnosticsBundle()
      .then(
        (dir) => setBundlePath(dir),
        (e) => (setBundlePath(''), setBundleError(rawError(e))),
      )
      .finally(() => setSaving(false));
  };
  const openBundle = () => {
    if (!bundlePath) return;
    setRevealError('');
    void reveal(bundlePath).catch((e) => {
      setBundlePath('');
      setRevealError(rawError(e));
    });
  };
  const hasExtra = !!(copyError || bundlePath || bundleError || revealError);
  return (
    <Row
      setting="diagnostics"
      top={hasExtra}
      label={t('about.diag.row')}
      desc={t('about.diag.desc')}
      extra={
        hasExtra && (
          <div style={{ display: 'grid', gap: 'var(--sp-8)' }}>
            {copyError && (
              <div role="alert">
                {t('about.diag.copyError', { error: plainError(t, copyError) })}
                <ErrorDetails t={t} details={copyError} />
              </div>
            )}
            {bundleError && (
              <div role="alert">
                {t('about.diag.bundleFailed', { error: plainError(t, bundleError) })}
                <ErrorDetails t={t} details={bundleError} />
              </div>
            )}
            {revealError && (
              <div role="alert">
                {t('about.diag.revealFailed', { error: plainError(t, revealError) })}
                <ErrorDetails t={t} details={revealError} />
              </div>
            )}
            {bundlePath && (
              <div className="sds" role="status" style={{ display: 'flex', alignItems: 'center', gap: 'var(--sp-8)', flexWrap: 'wrap' }}>
                <span>{t('about.diag.saved', { path: tilde(bundlePath) })}</span>
                <button type="button" className="btn" onClick={openBundle}>
                  {t('about.licences.reveal')}
                </button>
              </div>
            )}
          </div>
        )
      }
      control={
        <>
          {copyNote === 'copied' && <span role="status">{t('about.copied')}</span>}
          {copyNote === 'failed' && <span role="alert">{t('about.copyFailed')}</span>}
          <button
            type="button"
            className="btn"
            disabled={copying}
            aria-busy={copying || undefined}
            aria-label={t('about.diag.copyLabel')}
            onClick={copy}
          >
            {t('about.diag.copy')}
          </button>
          {app && (
            <button
              type="button"
              className="btn"
              disabled={saving}
              aria-busy={saving || undefined}
              onClick={save}
            >
              {t(saving ? 'about.diag.saving' : 'about.diag.bundle')}
            </button>
          )}
        </>
      }
    />
  );
}

/** THIRD_PARTY_NOTICES.md's table rows as "file — source — licence": markdown links and backticks dropped, the source and
 *  licence columns found by their headers (Source or Upstream; Licence or License). */
export function noticeRows(md: string): string[] {
  const cells = (l: string) => l.replace(/^\||\|$/g, '').split('|').map((c) => c.trim().replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/`/g, ''));
  const rule = (l = '') => /^\|[-| :]+\|$/.test(l);
  const lines = md.split('\n');
  const rows: string[] = [];
  let cols: { source: number; licence: number } | null = null;
  for (const [i, l] of lines.entries()) {
    if (!l.startsWith('|')) cols = null;
    else if (rule(l)) continue;
    else if (rule(lines[i + 1])) {
      const h = cells(l).map((c) => c.toLowerCase());
      cols = { source: h.findIndex((c) => c === 'source' || c === 'upstream'), licence: h.findIndex((c) => /^licen[cs]e$/.test(c)) };
    } else if (cols) {
      const c = cells(l);
      rows.push([c[0], c[cols.source], c[cols.licence]].join(' — '));
    }
  }
  return rows;
}
let cachedRows: string[] | null = null;
let loadingRows: Promise<string[]> | null = null;
function loadNoticeRows(): Promise<string[]> {
  if (cachedRows) return Promise.resolve(cachedRows);
  if (!loadingRows) {
    loadingRows = import('../../../THIRD_PARTY_NOTICES.md?raw')
      .then((m) => {
        cachedRows = noticeRows(m.default);
        return cachedRows;
      })
      .catch((e) => {
        loadingRows = null;
        throw e;
      });
  }
  return loadingRows;
}

/** The Legal card. View licences opens the notices list and its search in place below the card. The search lives inside
 *  that block, so a search typed right after closing cannot race the toggle (round 2's fix for the old details block). */
function Legal({ t }: { t: T }) {
  const info = useInfo();
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState(false);
  const [allRows, setAllRows] = useState<string[] | null>(cachedRows);
  const [loadFailed, setLoadFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (allRows !== null) return;
    let live = true;
    setLoadFailed(false);
    void loadNoticeRows().then(
      (r) => live && (setAllRows(r), setLoadFailed(false)),
      () => live && setLoadFailed(true),
    );
    return () => {
      live = false;
    };
  }, [allRows, attempt]);
  const retry = () => setAttempt((n) => n + 1);
  const q = query.trim().toLowerCase();
  const rows = useMemo(() => {
    const list = allRows ?? [];
    return q ? list.filter((r) => r.toLowerCase().includes(q)) : list;
  }, [allRows, q]);
  return (
    <>
      <Sec id="h-about-legal" title={t('about.section.legal')}>
        <Row
          setting="licences"
          label={t('about.licences.row')}
          desc={loadFailed || allRows === null ? '' : t('about.licences.desc', { n: String(allRows.length) })}
          extra={
            loadFailed && (
              <p className="conflict" role="alert">
                {t('about.licences.failed')}{' '}
                <button type="button" className="btn" onClick={retry}>
                  {t('about.licences.retry')}
                </button>
              </p>
            )
          }
          control={
            <button className="btn" aria-expanded={open} aria-controls="about-licences" disabled={loadFailed} onClick={() => setOpen(!open)}>
              {t('about.licences.view')}
            </button>
          }
        />
        {info?.resources && (
          <Row
            setting="licenceFiles"
            label={t('about.licences.files')}
            desc={t('about.licences.filesDesc')}
            control={
              // Finder opens the bundle's Resources with the Rust list selected; the npm list and the notices sit beside it.
              <button className="btn" onClick={() => void reveal(info.resources!, 'THIRD_PARTY_LICENSES_RUST.md')}>
                {t('about.licences.reveal')}
              </button>
            }
          />
        )}
      </Sec>
      {open && !loadFailed && (
        <div id="about-licences" data-licences style={{ display: 'grid', gap: 'var(--sp-8)', margin: 'calc(var(--sp-12) - var(--set-gap)) 0 var(--set-gap)' }}>
          <input {...PLAIN} className="search" type="search" placeholder={t('about.licences.search')} aria-label={t('about.licences.search')} value={query} onChange={(e) => setQuery(e.target.value)} />
          {q && rows.length === 0 && <p role="status">{t('about.licences.none', { query: query.trim() })}</p>}
          <ul
            tabIndex={0}
            aria-label={t('about.licences.row')}
            className="about-lic"
          >
            {rows.map((r, i) => (
              <li key={i}>{r}</li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

registerSettingsPage({
  id: 'about',
  title: 'About', // the nav reads `settings.page.about` (settings-about.ts) where the catalogue has it
  group: 'system',
  order: 90,
  fields: [{ key: 'buildInfo', at: '[data-setting="buildInfo"]' }],
  render: ({ t, core }) => (
    <>
      <Sec id="h-about-app" title={t('about.section.app')}>
        <Version t={t} />
        <Updates t={t} />
        <CliInstall t={t} />
        <Diagnostics t={t} />
      </Sec>
      <StorageReport t={t} core={core} />
      <Legal t={t} />
    </>
  ),
});
