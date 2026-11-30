// Lead structure m5 F2 (owner decision 11-29; mockup docs/design/lead-structure-m5/, frame F2): a bot is its memory and
// its history, not a job title. Its rows and its page say how long it has worked with you and how its work went; the
// one sentence it was made with lives in its SOUL.md only. The record is the core's (team/track.rs): counted from the
// task list, which no agent can edit.
import type { T } from '../i18n';
import type { TrackRecord } from './bots';

const family = (f: string) => (f === 'claude' ? 'Claude' : f === 'codex' ? 'Codex' : f); // program names, not words
const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { month: '2-digit', day: '2-digit' });

/** "With you since 11-12 · 23 tasks in 2 projects", or "No finished task yet". */
export function sinceLine(t: T, r: TrackRecord | undefined) {
  if (!r || !r.since) return t('bots.track.none');
  const done = r.tasks ? t(r.places === 1 ? 'bots.track.tasksOne' : 'bots.track.tasks', { n: r.tasks, places: r.places }) : t('bots.track.noTask');
  return `${t('bots.track.since', { date: day(r.since) })} · ${done}`;
}

/** "ran on Claude 19 times, on Codex 4". */
export function familiesLine(t: T, r: TrackRecord | undefined) {
  const runs = Object.entries(r?.families ?? {}).sort((a, b) => b[1] - a[1]);
  if (!runs.length) return '';
  return runs.map(([f, n], i) => t(i === 0 ? 'bots.track.ranFirst' : 'bots.track.ranMore', { family: family(f), n })).join(', ');
}

/** The bot page's Track record card: the totals, a row per task kind and family, and what "passed" means. */
export function TrackCard({ t, record: r }: { t: T; record: TrackRecord | undefined }) {
  return (
    <section className="bot-card bot-track" data-bot-track aria-label={t('bots.track')}>
      <header>
        {t('bots.track')} <small>{t('bots.track.note')}</small>
      </header>
      {!r || (r.tasks === 0 && r.reviews === 0) ? (
        <span className="dim">{t('bots.track.empty')}</span>
      ) : (
        <>
          <div className="bot-track-sum">
            {(
              [
                [r.tasks, 'bots.track.done'],
                [r.passed, 'bots.track.passed'],
                [r.reviews, 'bots.track.reviews'],
              ] as const
            ).map(([n, key]) => (
              <span key={key}>
                <b>{n}</b> {t(key)}
              </span>
            ))}
          </div>
          {r.rows.map((row) => {
            const all = row.done + row.dropped;
            return (
              <div className="bot-track-row" key={`${row.kind}:${row.family}`} data-track-row={`${row.kind}:${row.family}`}>
                <span>
                  {row.kind} · {family(row.family)}
                </span>
                <span className="dim">{t('bots.track.of', { n: row.passed, all })}</span>
                <span>{all ? Math.round((100 * row.passed) / all) : 0}%</span>
                {row.small && <span className="dim" data-small>{t('bots.track.small')}</span>}
              </div>
            );
          })}
          <p className="dim">{t('bots.track.means', { n: r.reviews, found: r.found })}</p>
        </>
      )}
    </section>
  );
}
