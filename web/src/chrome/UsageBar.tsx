// The status bar's part of the usage block (chrome/UsageBlock.tsx): one block per provider, its windows as two thin
// rows (or one), and for Antigravity a shared 5h/7d grid of two groups, a used-up group shrinking to a chip and any
// further group counted in a "+N" pill.
import type { T } from '../i18n';
import { AgentLogo } from '../tree/AgentLogo';
import { resetCount, type ResetRead } from '../usage/CodexResets';
import { barGroups, shortLeft, type AgyGroupView, type Window } from './usageWindows';

export const tone = (used: number) => (used >= 100 ? 'full' : used >= 80 ? 'warn' : undefined);

/** A window's bar; the popover uses it too. */
export const Meter = ({ w, cls }: { w: Window; cls: 'mini' | 'bar' }) => (
  <i className={cls} data-kind={w.kind} data-tone={tone(w.used)}>
    <b style={{ width: `${w.used > 0 ? Math.max(3, w.used) : 0}%` }} />
  </i>
);

type Left = (w: Window) => string;

function Figures({ w, left }: { w: Window; left: string }) {
  if (w.off) return <span className="usg-off">—</span>;
  return (
    <>
      <Meter w={w} cls="mini" />
      <span className="usg-pct" data-tone={tone(w.used)}>
        {w.used}%
      </span>
      {left && <span className="usg-left">{left}</span>}
    </>
  );
}

/** One or two rows. When both reset labels read the same, one tail on the right says it for both. */
function Rows({ rows, left }: { rows: Window[]; left: Left }) {
  const [a, b] = rows;
  const shared = !!b && !a.off && !b.off && !!a.resets_at && !!b.resets_at && left(a) === left(b);
  return (
    <>
      <span className="usg-rows" data-shared={shared || undefined}>
        {rows.map((w) => (
          <span className="usg-row" key={w.key} data-kind={w.kind}>
            <span className="usg-tag" aria-hidden={w.kind === 'model' || undefined}>
              {w.tag}
            </span>
            {w.kind === 'model' && <span className="sr">{w.label}</span>}
            <Figures w={w} left={shared || w.off || !w.resets_at ? '' : left(w)} />
          </span>
        ))}
      </span>
      {shared && <span className="usg-tail">{left(a)}</span>}
    </>
  );
}

export function ProviderBar({ t, agent, name, rows, stale, now, reset }: { t: T; agent: 'claude' | 'codex'; name: string; rows: Window[]; stale: boolean; now: number; reset?: ResetRead }) {
  const left: Left = (w) => shortLeft(t, w.resets_at - now);
  return (
    <span className="usg-p" data-usage={agent} data-stale={stale || undefined}>
      <AgentLogo kind={agent} size={12} />
      <span className="sr">{name}</span>
      {rows.length ? <Rows rows={rows} left={left} /> : <span className="usg-none">{t('usageBar.noData')}</span>}
      {reset && reset.available > 0 && (
        <span className="usg-rst" data-tip={resetCount(t, reset)}>
          <span aria-hidden="true">↺{reset.available}</span>
          <span className="sr">{resetCount(t, reset)}</span>
        </span>
      )}
    </span>
  );
}

function Matrix({ groups, left }: { groups: AgyGroupView[]; left: Left }) {
  const spans = (['h5', 'week'] as const).filter((k) => groups.some((g) => g[k]));
  return (
    <span className="usg-matrix" style={{ gridTemplateColumns: `repeat(${groups.length + 1}, auto)` }}>
      {spans.map((k) => (
        <span className="usg-line" key={k}>
          <span className="usg-tag">{groups.find((g) => g[k])![k]!.tag}</span>
          {groups.map((g) => {
            const w = g[k];
            return (
              <span className="usg-cell" key={g.name} data-group={g.letter} data-gemini={g.gemini || undefined}>
                <span className="usg-dot" aria-hidden="true">
                  {g.letter}
                </span>
                <span className="sr">{g.name}</span>
                {w ? <Figures w={w} left={w.off || !w.resets_at ? '' : left(w)} /> : <span className="usg-off">—</span>}
              </span>
            );
          })}
        </span>
      ))}
    </span>
  );
}

function Chip({ group, left }: { group: AgyGroupView; left: Left }) {
  const w = group.week && !group.week.off ? group.week : group.h5!;
  return (
    <span className="usg-chip" data-group={group.letter} data-tip={group.name}>
      <span className="usg-chip-name" aria-hidden="true">
        {group.short}
      </span>
      <span className="sr">{group.name}</span>
      <span className="usg-chip-pct">{w.used}%</span>
      {!!w.resets_at && <span className="usg-left">{left(w)}</span>}
    </span>
  );
}

/** Both groups usable: the grid. One usable: its two rows, the used-up one a chip beside them. A group on its own is
 *  never a chip. */
export function AgyBar({ t, groups, compact, stale, now }: { t: T; groups: AgyGroupView[]; compact: boolean; stale: boolean; now: number }) {
  const left: Left = (w) => shortLeft(t, w.resets_at - now);
  const shown = barGroups(groups);
  const open = shown.length === 1 ? shown : shown.filter((g) => !g.collapsed);
  const chips = shown.filter((g) => !open.includes(g));
  const windows = (g: AgyGroupView) => [g.h5, g.week].filter((w): w is Window => !!w);
  const usable = (g: AgyGroupView) => windows(g).filter((w) => !w.off);
  // Every group without a place is counted, in Compact also one whose windows are all off: it has no row.
  const hidden = groups.filter((g) => !shown.includes(g) || (compact && !usable(g).length));
  const more = hidden.map((g) => g.name).join(t('chrome.listSep'));
  // Compact: one row per group, its most used window, named by the group.
  const short = shown.flatMap((g) => {
    const on = usable(g);
    return on.length ? [{ ...on.reduce((a, w) => (w.used > a.used ? w : a)), tag: g.letter }] : [];
  });
  return (
    <span className="usg-p" data-usage="antigravity" data-stale={stale || undefined}>
      <span className="usg-logo">
        <AgentLogo kind="acp" name="Antigravity" size={12} />
        {!compact && open.length === 1 && chips.length > 0 && <span className="usg-sub">{open[0].short}</span>}
      </span>
      <span className="sr">Antigravity</span>
      {groups.length === 0 ? (
        <span className="usg-none">{t('usageBar.noData')}</span>
      ) : compact ? (
        <Rows rows={short} left={left} />
      ) : (
        <>
          {open.length > 1 && <Matrix groups={open} left={left} />}
          {open.length === 1 && <Rows rows={windows(open[0])} left={left} />}
          {chips.map((g) => (
            <Chip key={g.name} group={g} left={left} />
          ))}
        </>
      )}
      {hidden.length > 0 && (
        <span className="usg-more" data-tip={more}>
          <span aria-hidden="true">+{hidden.length}</span>
          <span className="sr">{more}</span>
        </span>
      )}
    </span>
  );
}
