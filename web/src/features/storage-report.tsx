// Settings > About: what uses the disk in the data folder of this Mac (crates/nunchiro-core/src/storage_report.rs). It reads
// sizes only and deletes nothing. A kind shows its size; a press on it opens the age and the state of the sessions.
import './storage-report.css';
import { useRef, useState } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { ErrorDetails, plainError, rawError } from '../errors';
import { Icon } from '../icons/Icon';
import { Row, Sec } from '../settings/shell/Row';

const AGES = ['day', 'week', 'month', 'older'] as const;
const STATES = ['running', 'ended', 'closed', 'gone', 'unknown'] as const;
type Kind = 'codex_sessions' | 'antigravity_sessions' | 'claude_sessions' | 'session_files' | 'providers' | 'chat_events' | 'board_tasks' | 'backups' | 'logs' | 'worktrees' | 'other';
type Part = { state: (typeof STATES)[number]; age: (typeof AGES)[number]; bytes: number };
type Kept = { kind: Kind; bytes: number; files: number; complete: boolean; parts: Part[] };
type Report = { bytes: number; files: number; free_bytes: number | null; complete: boolean; stopped?: 'time' | 'entries'; unreadable: number; rows: Kept[] };

const lang = () => document.documentElement.lang || undefined;
/** Decimal units, as the Finder and `nunchiro machine storage` show them. */
function size(bytes: number): string {
  if (!bytes) return '0';
  const [unit, by, digits] = bytes < 1e6 ? (['kilobyte', 1e3, 0] as const) : bytes < 1e9 ? (['megabyte', 1e6, 0] as const) : (['gigabyte', 1e9, 2] as const);
  return new Intl.NumberFormat(lang(), { style: 'unit', unit, minimumFractionDigits: digits, maximumFractionDigits: digits }).format(Math.max(bytes / by, digits ? 0 : 1));
}
const sum = (parts: Part[]) => parts.reduce((n, p) => n + p.bytes, 0);

/** The age of one kind, with a line for each session state; a kind that belongs to no session has its ages only. */
function Ages({ t, row }: { t: T; row: Kept }) {
  const states = STATES.filter((s) => row.parts.some((p) => p.state === s));
  const ofSessions = states.some((s) => s !== 'unknown');
  return (
    <table className="stable" aria-label={t(`storage.kind.${row.kind}`)}>
      <thead>
        <tr>
          {ofSessions && (
            <>
              <th scope="col">{t('storage.state')}</th>
              <th scope="col" className="num st-wide">{t('storage.size')}</th>
            </>
          )}
          {AGES.map((a) => (
            <th key={a} scope="col" className="num">
              {t(`storage.age.${a}`)}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {states.map((s) => {
          const parts = row.parts.filter((p) => p.state === s);
          const total = size(sum(parts)) + (row.complete ? '' : '+');
          return (
            <tr key={s}>
              {ofSessions && (
                <>
                  <th scope="row">
                    {t(`storage.state.${s}`)}{' '}
                    <span className="st-narrow">{total}</span>
                  </th>
                  <td className="num st-wide">{total}</td>
                </>
              )}
              {AGES.map((a) => (
                <td key={a} className="num">
                  {size(sum(parts.filter((p) => p.age === a)))}
                </td>
              ))}
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

export function StorageReport({ t, core }: { t: T; core: CoreClient }) {
  const [report, setReport] = useState<Report | null>(null);
  const [at, setAt] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [open, setOpen] = useState<ReadonlySet<Kind>>(new Set()); // kept while the page is open, a new measure included
  const asked = useRef(false); // a second press comes before the button shows as disabled
  const measure = () => {
    if (asked.current) return;
    asked.current = true;
    setBusy(true);
    setError('');
    void (core.request({ op: 'storage_report' }) as Promise<{ report: Report }>)
      .then(
        (r) => {
          setReport(r.report);
          setAt(new Date().toLocaleTimeString(lang(), { hour: 'numeric', minute: '2-digit' }));
        },
        (e) => setError(rawError(e)),
      )
      .finally(() => {
        asked.current = false;
        setBusy(false);
      });
  };
  const toggle = (kind: Kind) =>
    setOpen((was) => {
      const now = new Set(was);
      if (!now.delete(kind)) now.add(kind);
      return now;
    });
  const more = (complete: boolean) => (complete ? '' : '+');
  const rows = report ? [...report.rows].sort((a, b) => b.bytes - a.bytes) : [];
  // Which of two causes left out one kind is not in the answer.
  const notMeasured = !report?.stopped ? 'storage.noRead' : report.unreadable ? 'storage.noEither' : report.stopped === 'time' ? 'storage.noTime' : 'storage.noEntries';
  const cut = report && !report.complete && [
    report.stopped && t(report.stopped === 'time' ? 'storage.cutTime' : 'storage.cutEntries'),
    report.unreadable > 0 && t('storage.cutRead', { count: report.unreadable.toLocaleString(lang()) }),
    t('storage.cutPlus'),
  ];
  return (
    <Sec id="h-about-storage" title={t('storage.title')} help={t('storage.help')}>
      <Row
        setting="storage"
        label={
          report
            ? [t('storage.total', { size: size(report.bytes) + more(report.complete) }), report.free_bytes !== null && t('storage.free', { size: size(report.free_bytes) })].filter(Boolean).join(' · ')
            : t('storage.none')
        }
        desc={<span role="status">{busy ? `${t('storage.busy')} ${t('storage.wait')}` : report ? t('storage.at', { time: at }) : t('storage.wait')}</span>}
        extra={
          <>
            {error && (
              <div role="alert">
                {t('storage.failed', { error: plainError(t, error) })}
                <ErrorDetails t={t} details={error} />
              </div>
            )}
            {cut && (
              <p className="st-cut" role="status">
                <b>{t('storage.cut')}</b> {cut.filter(Boolean).join(' ')}
              </p>
            )}
          </>
        }
        control={
          <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={measure}>
            {t(report ? 'storage.again' : 'storage.measure')}
          </button>
        }
      />
      {rows.map((row) => {
        const shown = open.has(row.kind);
        const id = `storage-${row.kind}`;
        return (
          <div key={row.kind} className="st-kind">
            <button type="button" aria-expanded={shown} aria-controls={shown ? id : undefined} onClick={() => toggle(row.kind)}>
              <Icon name="chevron-right" size={12} />
              <span>{t(`storage.kind.${row.kind}`)}</span>
              <b>{size(row.bytes) + more(row.complete)}</b>
            </button>
            {shown && (
              <div id={id} className="st-ages">
                {row.bytes ? <Ages t={t} row={row} /> : <p>{t(notMeasured)}</p>}
              </div>
            )}
          </div>
        );
      })}
      {rows.length ? <div className="scard-help st-foot">{t('storage.foot')}</div> : <p className="empty">{t(busy ? 'storage.busyText' : report ? 'storage.empty' : 'storage.press')}</p>}
    </Sec>
  );
}
