// The question before an own hook, skill or agent plugin is turned on: the commands that its hooks run, in groups by event,
// as `nunchiro extensions on` lists them. The line above the answers says "All" only when the core left nothing out.
import type { T } from '../i18n';
import { AlertSheet } from '../tree/Dialogs';
import type { ExtItem } from './extensions';
import { HookGroups } from './HookGroups';
import './turn-on.css';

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
          <HookGroups t={t} lines={lines} />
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
