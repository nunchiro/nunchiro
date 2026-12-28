// The question before an own hook, skill or agent plugin is turned on: the commands that its hooks run, in groups by event,
// as `nunchiro extensions on` lists them. The line above the answers says "All" only when the core left nothing out.
import type { T } from '../i18n';
import { AlertSheet } from '../tree/Dialogs';
import type { HookLine } from './extension-files';
import type { ExtItem } from './extensions';
import './turn-on.css';

/** In the order of a session; an event without words here comes last, under its own name. */
const EVENTS = ['SessionStart', 'UserPromptSubmit', 'PreToolUse', 'PostToolUse', 'PermissionRequest', 'Notification', 'Stop', 'SubagentStart', 'SubagentStop'] as const;
const known = (g: HookLine[]) => EVENTS.find((e) => e === g[0].event);
const place = (g: HookLine[]) => EVENTS.indexOf(known(g) ?? 'SubagentStop') + (known(g) ? 0 : 1);
/** The program of a command, quotes and all; the rest is its arguments. */
const PROGRAM = /^(?:"[^"]*"|'[^']*'|[^\s"'])+/;

function groups(lines: HookLine[]) {
  const by = new Map<string, HookLine[]>();
  for (const l of lines) {
    const key = JSON.stringify([l.event, l.matcher]);
    by.set(key, [...(by.get(key) ?? []), l]);
  }
  return [...by.values()].sort((a, b) => place(a) - place(b));
}

export function TurnOnSheet({ t, item, error, onCancel, onConfirm }: { t: T; item: ExtItem; error: string; onCancel: () => void; onConfirm: () => void }) {
  const { hook_lines: lines = [], hook_total: total, hook_cut: cut = 0, hook_other: other = 0, hook_more: more } = item;
  const count = (key: 'runs' | 'all' | 'missing' | 'cut' | 'kind', n: number) => t(`turnOn.${key}.${n === 1 ? 'one' : 'other'}`, { n, total: total ?? n });
  const missing = (total ?? 0) - lines.length;
  const left = [missing > 0 && count('missing', missing), cut && count('cut', cut), other && count('kind', other)].filter(Boolean).join(' ');
  const older = total === undefined && !!lines.length; // its list has the old limit, and nothing says what is missing
  const warn = !older && (!!left || (more && !!lines.length));
  return (
    <AlertSheet wide resize className="tn" label={t(`turnOn.ask.${item.kind}`, { name: item.name })} onClose={onCancel}>
      <p className="tn-lede">{older ? t('extView.onRuns') : lines.length ? count('runs', total!) : t('extView.onOwn')}</p>
      {!!lines.length && (
        <div className="tn-list" role="group" aria-label={t('extView.hooksOf', { name: item.name })} tabIndex={0}>
          {groups(lines).map((g) => {
            const { event, matcher } = g[0];
            const when = known(g);
            return (
              <div key={JSON.stringify([event, matcher])} className="tn-g">
                <h3>
                  <b className={when ? undefined : 'mono'}>{when ? t(`turnOn.when.${when}`) : event}</b>
                  {matcher && matcher !== '*' && <span className="tn-m">{matcher}</span>}
                  {when && <span className="tn-e mono">{event}</span>}
                  <span className="tn-n">{g.length}</span>
                </h3>
                <ul>
                  {g.map(({ command }, i) => {
                    const program = PROGRAM.exec(command)?.[0] ?? '';
                    return (
                      <li key={i} className="mono">
                        <b>{program}</b>
                        {command.slice(program.length)}
                      </li>
                    );
                  })}
                </ul>
              </div>
            );
          })}
        </div>
      )}
      {(warn || !!lines.length) && (
        <p className={warn ? 'tn-note cut' : 'tn-note'}>
          {warn ? (
            <>
              {left && <b>{left}</b>} {t(more ? 'extView.onOwn' : 'turnOn.read')}
            </>
          ) : older ? (
            t('extView.onRunsMore')
          ) : (
            count('all', lines.length)
          )}
        </p>
      )}
      {error && (
        <div role="alert" className="rmerr">
          {error}
        </div>
      )}
      <p className="rmacts">
        <button type="button" className="btn" onClick={onCancel}>
          {t('extView.cancel')}
        </button>
        {/* WebKit focuses no pressed button: the focus would leave the question, and Escape would close Settings. */}
        <button type="button" className="btn p" onMouseDown={(e) => e.preventDefault()} onClick={onConfirm}>
          {t('extView.onConfirm')}
        </button>
      </p>
    </AlertSheet>
  );
}
