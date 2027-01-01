// The Project notes tab (approved lead-structure mockup, frame F5): Decisions, Roadmap and Progress log, read from the
// project's .nunchiro/notes/ files; Open folder shows them in Finder.
import type { T } from '../i18n';
import { basename } from '../tree';
import { NOTES_DIR, useNotesNow, type LineState } from './projectNotes';
import './projectNotes.css';

/** "2026-11-29" as the mockup's "11-29"; a time stays as it is. */
const short = (date: string) => (/^\d{4}-\d\d-\d\d/.test(date) ? date.slice(5) : date);
/** A progress line's time: "05:58" today, else its day. */
function when(at: string) {
  const [date, time] = at.split(' ');
  const today = new Date();
  const iso = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
  return date === iso && time ? time : short(date);
}

/** A line's source as the record has it; a line the record does not hold never shows a source of its own. */
const lineSource = (t: T, state: LineState, source: string) => (state === 'file' ? t('pnotes.fileEdit') : state === 'changed' ? t('pnotes.changed') : state === 'removed' ? t('pnotes.removed') : source);

export const DocIcon = ({ size = 16 }: { size?: number }) => (
  <svg viewBox="0 0 16 16" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d="M4 1.75h8v12.5H4Z" />
    <path d="M6 5h4M6 7.5h4M6 10h2.5" />
  </svg>
);
const ExtIcon = () => (
  <svg viewBox="0 0 16 16" width={14} height={14} fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d="M9 2.75h4.25V7M13 3 7.5 8.5M11.5 9.5v3.75h-9v-9h3.75" />
  </svg>
);

export function NotesView({ t, project }: { t: T; project: string }) {
  const notes = useNotesNow()[project];
  const folder = `${project}/${NOTES_DIR}`;
  const reveal = () => {
    if ('__TAURI_INTERNALS__' in window) void import('@tauri-apps/plugin-opener').then((o) => o.revealItemInDir(folder)).catch(() => {});
  };
  return (
    <div className="notesv" data-notes-view={project}>
      <div className="nv-h">
        <DocIcon />
        <h3>{t('pnotes.title')}</h3>
        <span className="m">
          {basename(project)} · {NOTES_DIR}/{notes?.started ? ` · ${notes.started.replace(/started \d{4}-/, 'started ')}` : ''}
        </span>
        <span className="sp" />
        <button type="button" className="nv-open" onClick={reveal}>
          <ExtIcon />
          {t('pnotes.openFolder')}
        </button>
      </div>
      {!notes ? (
        <p className="nv-none">{t('pnotes.none')}</p>
      ) : (
        <>
          <div className="nv-grid" data-single={notes.has_road || undefined}>
            <section className="nv-card" aria-label={t('pnotes.decisions')} data-notes-card="decisions">
              <header>
                {t('pnotes.decisions')} <small>{t('pnotes.decisionsNote')}</small>
              </header>
              {notes.decisions.length === 0 && <p className="nv-empty">{t('pnotes.decisionsEmpty')}</p>}
              {notes.decisions.map((d, i) => (
                <div className="nv-row" key={i}>
                  <span className="d">{short(d.date)}</span>
                  <span className="tx">
                    {d.text}
                    {d.quote && <span className="q"> {t('pnotes.userWords', { quote: d.quote })}</span>}
                  </span>
                  <span className="s" data-line={d.state}>
                    {lineSource(t, d.state, d.source)}
                  </span>
                </div>
              ))}
            </section>
            {!notes.has_road && (
              <section className="nv-card" aria-label={t('pnotes.roadmap')} data-notes-card="roadmap">
                <header>
                  {t('pnotes.roadmap')} <small>{t('pnotes.roadmapNote')}</small>
                </header>
                {notes.roadmap.length === 0 && <p className="nv-empty">{t('pnotes.roadmapEmpty')}</p>}
                {notes.roadmap.map((m) => (
                  <div className="nv-ms" key={m.n} data-state={m.state}>
                    <i className="sdot" data-dot={m.state === 'done' ? 'done' : m.state === 'run' ? 'run' : 'idle'} aria-hidden />
                    <span className="tx">
                      {m.n} · {m.title}
                    </span>
                    <span className="s">{m.status || t('pnotes.notStarted')}</span>
                  </div>
                ))}
              </section>
            )}
          </div>
          <section className="nv-card" aria-label={t('pnotes.progress')} data-notes-card="progress">
            <header>
              {t('pnotes.progress')} <small>{t('pnotes.progressNote')}</small>
            </header>
            {notes.progress.length === 0 && <p className="nv-empty">{t('pnotes.progressEmpty')}</p>}
            {notes.progress.map((p, i) => (
              <div className="nv-row" key={i}>
                <span className="d">{when(p.at)}</span>
                <span className="tx">{p.text}</span>
                <span className="s" data-line={p.state}>
                  {lineSource(t, p.state, p.who)}
                </span>
              </div>
            ))}
          </section>
        </>
      )}
    </div>
  );
}
